//! One call's media, running as a task: the sockets, the connection, and the
//! voice between them and the sound devices.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};
use str0m::IceConnectionState;
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use tokio::time::{interval, sleep_until, MissedTickBehavior};
use tracing::debug;

use crate::peer::{Peer, PeerOutput};
use crate::voice::{Voice, PACKET};
use crate::{MediaError, FRAME, RATE};

/// How long a connection may take to come up before the call gives up on it.
const CONNECT_FOR: Duration = Duration::from_secs(25);

/// How long a connection that dropped may take to come back.
const LOST_FOR: Duration = Duration::from_secs(10);

/// The most addresses one side offers. Each costs about 90 characters of the
/// handshake, and few computers have more than this worth trying.
const MOST_ADDRESSES: usize = 6;

/// How much audio each ring buffer holds: half a second.
const BUFFERED: usize = RATE as usize / 2;

/// Where this side may be reached.
#[derive(Clone, Debug)]
pub enum Addresses {
    /// Every address of this computer's interfaces, but loopback and
    /// link-local.
    Interfaces,
    /// Only these, for a test on one machine.
    Only(Vec<IpAddr>),
}

pub struct CallSetup {
    pub id: String,
    /// `None` on the side that answered the ring, which makes the offer;
    /// the caller's side has the offer already.
    pub offer: Option<String>,
    pub addresses: Addresses,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MediaEvent {
    /// This side's handshake, for IRC to carry.
    Handshake {
        id: String,
        handshake: String,
    },
    Connected {
        id: String,
    },
    /// The connection never came up, or went and did not come back.
    Failed {
        id: String,
        why: String,
    },
}

/// The call's ends of the sound, as 48 kHz mono samples.
pub struct AudioPorts {
    microphone: HeapCons<f32>,
    speaker: HeapProd<f32>,
}

/// The device's ends: what fills the microphone and drains the speaker.
pub struct AudioEnds {
    pub microphone: HeapProd<f32>,
    pub speaker: HeapCons<f32>,
}

impl AudioPorts {
    pub fn pair() -> (AudioPorts, AudioEnds) {
        let (microphone_in, microphone_out) = HeapRb::<f32>::new(BUFFERED).split();
        let (speaker_in, speaker_out) = HeapRb::<f32>::new(BUFFERED).split();
        let ports = AudioPorts {
            microphone: microphone_out,
            speaker: speaker_in,
        };
        let ends = AudioEnds {
            microphone: microphone_in,
            speaker: speaker_out,
        };
        (ports, ends)
    }
}

enum Control {
    Complete(String),
    Muted(bool),
    Held(bool),
    Stop,
}

/// A running call's media. Dropping it ends the media.
pub struct CallMedia {
    control: mpsc::UnboundedSender<Control>,
}

impl CallMedia {
    /// The other side's answer to this side's offer.
    pub fn complete(&self, answer: String) {
        let _ = self.control.send(Control::Complete(answer));
    }

    pub fn set_muted(&self, muted: bool) {
        let _ = self.control.send(Control::Muted(muted));
    }

    /// Held, nothing is sent or played; the connection stays up.
    pub fn set_held(&self, held: bool) {
        let _ = self.control.send(Control::Held(held));
    }
}

impl Drop for CallMedia {
    fn drop(&mut self) {
        let _ = self.control.send(Control::Stop);
    }
}

/// Starts a call's media on the current Tokio runtime. Its handshake, and
/// how it goes, come back on `events`.
pub fn start(
    setup: CallSetup,
    audio: AudioPorts,
    events: mpsc::UnboundedSender<MediaEvent>,
) -> CallMedia {
    let (control, commands) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        let id = setup.id.clone();
        if let Err(error) = run(setup, audio, commands, &events).await {
            let _ = events.send(MediaEvent::Failed {
                id,
                why: error.to_string(),
            });
        }
    });
    CallMedia { control }
}

struct Inbound {
    local: SocketAddr,
    source: SocketAddr,
    data: Vec<u8>,
}

async fn run(
    setup: CallSetup,
    mut audio: AudioPorts,
    mut commands: mpsc::UnboundedReceiver<Control>,
    events: &mpsc::UnboundedSender<MediaEvent>,
) -> Result<(), MediaError> {
    let id = setup.id;
    let (sockets, mut inbound, _readers) = bind(&setup.addresses).await?;
    let locals: Vec<SocketAddr> = sockets.keys().copied().collect();
    let started = Instant::now();
    let (mut peer, handshake) = match &setup.offer {
        None => Peer::offer(started, &locals)?,
        Some(offer) => Peer::answer(started, &locals, offer)?,
    };
    let _ = events.send(MediaEvent::Handshake {
        id: id.clone(),
        handshake,
    });

    let mut voice = Voice::new()?;
    let mut held = false;
    let mut connected = false;
    let mut lost_since: Option<Instant> = None;
    let mut frame = [0.0; FRAME];
    let mut clock = interval(Duration::from_millis(10));
    clock.set_missed_tick_behavior(MissedTickBehavior::Skip);

    loop {
        let wake = loop {
            match peer.poll() {
                PeerOutput::Timeout(at) => break at,
                PeerOutput::Transmit(transmit) => {
                    if let Some(socket) = sockets.get(&transmit.source) {
                        let _ = socket.try_send_to(&transmit.contents, transmit.destination);
                    }
                }
                PeerOutput::Connected => {
                    if !connected {
                        connected = true;
                        let _ = events.send(MediaEvent::Connected { id: id.clone() });
                    }
                }
                PeerOutput::Ice(state) => {
                    debug!(call = %id, ?state, "call connection");
                    lost_since = match state {
                        IceConnectionState::Disconnected => lost_since.or(Some(Instant::now())),
                        _ => None,
                    };
                }
                PeerOutput::Audio(packet) => {
                    if !held {
                        let decoded = voice.play(&packet);
                        audio.speaker.push_slice(&decoded);
                    }
                }
                PeerOutput::Closed => {
                    return Err(MediaError::Setup("the connection closed".into()));
                }
            }
        };

        tokio::select! {
            _ = sleep_until(wake.into()) => peer.tick(Instant::now()),
            Some(packet) = inbound.recv() => {
                peer.receive(Instant::now(), packet.source, packet.local, &packet.data);
            }
            _ = clock.tick() => {
                let now = Instant::now();
                while audio.microphone.occupied_len() >= FRAME {
                    audio.microphone.pop_slice(&mut frame);
                    if held {
                        continue;
                    }
                    if let Some(packet) = voice.capture(&frame) {
                        if connected {
                            peer.send_audio(now, &packet, PACKET);
                        }
                    }
                }
                if !connected && now.duration_since(started) > CONNECT_FOR {
                    return Err(MediaError::Setup("no way through to the other side".into()));
                }
                if lost_since.is_some_and(|since| now.duration_since(since) > LOST_FOR) {
                    return Err(MediaError::Setup("the connection dropped".into()));
                }
                peer.tick(now);
            }
            command = commands.recv() => match command {
                Some(Control::Complete(answer)) => peer.complete(&answer)?,
                Some(Control::Muted(muted)) => voice.muted = muted,
                Some(Control::Held(now_held)) => held = now_held,
                Some(Control::Stop) | None => {
                    peer.close();
                    // Let the close go out before the sockets do.
                    while let PeerOutput::Transmit(transmit) = peer.poll() {
                        if let Some(socket) = sockets.get(&transmit.source) {
                            let _ = socket.try_send_to(&transmit.contents, transmit.destination);
                        }
                    }
                    return Ok(());
                }
            },
        }
    }
}

/// One socket per address, each read by its own task into one queue.
async fn bind(
    addresses: &Addresses,
) -> Result<
    (
        HashMap<SocketAddr, Arc<UdpSocket>>,
        mpsc::Receiver<Inbound>,
        Readers,
    ),
    MediaError,
> {
    let ips = match addresses {
        Addresses::Interfaces => interface_addresses(),
        Addresses::Only(ips) => ips.clone(),
    };
    let (sender, inbound) = mpsc::channel(256);
    let mut sockets = HashMap::new();
    let mut readers = Readers(Vec::new());
    for ip in ips.into_iter().take(MOST_ADDRESSES) {
        let Ok(socket) = UdpSocket::bind((ip, 0)).await else {
            continue;
        };
        let Ok(local) = socket.local_addr() else {
            continue;
        };
        let socket = Arc::new(socket);
        sockets.insert(local, socket.clone());
        let sender = sender.clone();
        readers.0.push(tokio::spawn(async move {
            let mut buffer = vec![0; 2000];
            loop {
                let Ok((read, source)) = socket.recv_from(&mut buffer).await else {
                    continue;
                };
                let packet = Inbound {
                    local,
                    source,
                    data: buffer[..read].to_vec(),
                };
                if sender.send(packet).await.is_err() {
                    return;
                }
            }
        }));
    }
    if sockets.is_empty() {
        return Err(MediaError::NoAddress);
    }
    Ok((sockets, inbound, readers))
}

/// The tasks reading the sockets, stopped with the call so the ports close.
struct Readers(Vec<tokio::task::JoinHandle<()>>);

impl Drop for Readers {
    fn drop(&mut self) {
        for reader in &self.0 {
            reader.abort();
        }
    }
}

fn interface_addresses() -> Vec<IpAddr> {
    let Ok(interfaces) = if_addrs::get_if_addrs() else {
        return Vec::new();
    };
    interfaces
        .into_iter()
        .map(|interface| interface.ip())
        .filter(|ip| match ip {
            IpAddr::V4(ip) => !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified(),
            // Link-local needs a scope a handshake cannot carry.
            IpAddr::V6(ip) => {
                !ip.is_loopback() && !ip.is_unicast_link_local() && !ip.is_unspecified()
            }
        })
        .collect()
}
