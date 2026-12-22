//! One call's media, running as a task: the sockets, the connection, and the
//! voice between them and the sound devices.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};
use str0m::{Candidate, IceConnectionState};
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use tokio::time::{interval, sleep_until, timeout_at, MissedTickBehavior};
use tracing::{debug, warn};

use crate::peer::{Peer, PeerOutput};
use crate::stun;
use crate::turn::{self, Handled, Turn};
use crate::video::{Decoding, Encoded, Encoding, Frame};
use crate::voice::{Voice, PACKET};
use crate::{MediaError, FRAME, RATE};

/// How long a connection may take to come up before the call gives up on it.
const CONNECT_FOR: Duration = Duration::from_secs(25);

/// How long a connection that dropped may take to come back.
const LOST_FOR: Duration = Duration::from_secs(10);

/// The most addresses one side offers. Each costs about 90 characters of the
/// handshake, and few computers have more than this worth trying.
const MOST_ADDRESSES: usize = 6;

/// How long a STUN server has to answer before the call goes on without it.
const ASK_STUN_FOR: Duration = Duration::from_millis(1500);

/// How long a TURN server has to hand over a relay. Longer than STUN's: it
/// takes two round trips, the second signed.
const ALLOCATE_FOR: Duration = Duration::from_secs(3);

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
    /// A `stun:` URL to ask for this side's address beyond a NAT, or `None`
    /// to offer only the interfaces' own.
    pub stun: Option<String>,
    /// A relay for when the two sides cannot reach each other.
    pub turn: Option<TurnSetup>,
    /// Offer only the relay's address, so the other side never learns this
    /// one. The call fails rather than go without the relay.
    pub relay_only: bool,
    /// Pictures, for a video call. A build without the `video` feature
    /// carries the sound and leaves these be.
    pub video: Option<VideoLink>,
}

/// A video call's pictures: the camera's frames in, the other side's out.
pub struct VideoLink {
    /// Frames to send, already the call's size; `None` with the camera off.
    pub camera: Option<std::sync::mpsc::Receiver<Frame>>,
    /// The other side's frames, decoded. One the window is not ready for is
    /// dropped, never queued.
    pub screen: mpsc::Sender<Frame>,
}

#[derive(Clone, Debug)]
pub struct TurnSetup {
    /// `turn:host[:port]`, over UDP.
    pub url: String,
    pub username: String,
    pub password: String,
}

/// A relay in use: the allocation, and the socket that reaches its server.
struct Relay {
    turn: Turn,
    socket: Arc<UdpSocket>,
    /// That socket's own address.
    base: SocketAddr,
    server: SocketAddr,
    relayed: SocketAddr,
}

impl Relay {
    fn to_server(&self, packet: &[u8]) {
        let _ = self.socket.try_send_to(packet, self.server);
    }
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
        /// Why, in words for the person calling, where it is something they
        /// can act on: a TURN login that was refused, say.
        problem: Option<String>,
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
    Camera(Option<std::sync::mpsc::Receiver<Frame>>),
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

    /// A camera's frames to send from now on, or `None` to stop sending
    /// pictures. Nothing in a call that is not a video call.
    pub fn set_camera(&self, camera: Option<std::sync::mpsc::Receiver<Frame>>) {
        let _ = self.control.send(Control::Camera(camera));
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
            let problem = matches!(error, MediaError::Relay(_)).then(|| error.to_string());
            let _ = events.send(MediaEvent::Failed {
                id,
                why: error.to_string(),
                problem,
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
    let relay_only = setup.relay_only;
    let mut relay = match &setup.turn {
        Some(turn) => match allocate(turn, &sockets, &mut inbound).await {
            Ok(relay) => Some(relay),
            Err(why) if relay_only => return Err(MediaError::Relay(why)),
            Err(why) => {
                warn!(%why, "going on without the TURN server");
                None
            }
        },
        None if relay_only => {
            return Err(MediaError::Relay(
                "relaying every call needs a TURN server to relay through".into(),
            ))
        }
        None => None,
    };
    let mut candidates: Vec<Candidate> = Vec::new();
    if !relay_only {
        candidates.extend(
            sockets
                .keys()
                .filter_map(|local| Candidate::host(*local, "udp").ok()),
        );
        if let Some(server) = &setup.stun {
            for (public, base) in ask_stun(server, &sockets, &mut inbound).await {
                if let Ok(candidate) = Candidate::server_reflexive(public, base, "udp") {
                    candidates.push(candidate);
                }
            }
        }
    }
    if let Some(relay) = &relay {
        match Candidate::relayed(relay.relayed, relay.base, "udp") {
            Ok(candidate) => candidates.push(candidate),
            Err(_) if relay_only => {
                return Err(MediaError::Relay(
                    "the TURN server gave a relay address that cannot be used".into(),
                ))
            }
            Err(_) => {}
        }
    }
    let started = Instant::now();
    let (mut peer, handshake) = match &setup.offer {
        None => Peer::offer(started, &candidates, setup.video.is_some())?,
        Some(offer) => Peer::answer(started, &candidates, offer)?,
    };
    let _ = events.send(MediaEvent::Handshake {
        id: id.clone(),
        handshake,
    });

    let (mut encoding, decoding) = match setup.video {
        Some(link) => (
            link.camera.map(Encoding::start),
            Some(Decoding::start(link.screen)),
        ),
        None => (None, None),
    };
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
                PeerOutput::Transmit(transmit) => send(&transmit, &sockets, &mut relay),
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
                PeerOutput::Video(frame) => {
                    if let (Some(decoding), false) = (&decoding, held) {
                        decoding.decode(frame);
                    }
                }
                PeerOutput::KeyframeWanted => {
                    if let Some(encoding) = &encoding {
                        encoding.want_keyframe();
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
                let now = Instant::now();
                let from_server = relay
                    .as_mut()
                    .filter(|relay| packet.local == relay.base && packet.source == relay.server);
                match from_server {
                    Some(relay) => match relay.turn.handle(now, &packet.data) {
                        Handled::Data(from, data) => peer.receive(now, from, relay.relayed, &data),
                        Handled::Send(request) => relay.to_server(&request),
                        Handled::Refused(why) if relay_only => return Err(MediaError::Relay(why)),
                        Handled::Refused(why) => warn!(%why, "the TURN server stopped relaying"),
                        Handled::Allocated { .. } | Handled::Nothing => {}
                    },
                    None => peer.receive(now, packet.source, packet.local, &packet.data),
                }
            }
            encoded = next_encoded(&mut encoding) => match encoded {
                Some(encoded) if connected && !held => {
                    peer.send_video(Instant::now(), &encoded.data, encoded.time);
                }
                Some(_) => {}
                // The camera went: no pictures until another is set.
                None => encoding = None,
            },
            _ = clock.tick() => {
                let now = Instant::now();
                if decoding.as_ref().is_some_and(Decoding::wants_keyframe) {
                    peer.request_keyframe();
                }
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
                if let Some(active) = relay.as_mut() {
                    match active.turn.tick(now) {
                        Ok(due) => due.iter().for_each(|packet| active.to_server(packet)),
                        Err(why) if relay_only => return Err(MediaError::Relay(why)),
                        Err(why) => {
                            warn!(%why, "going on without the TURN server");
                            relay = None;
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
                Some(Control::Camera(camera)) => encoding = camera.map(Encoding::start),
                Some(Control::Held(now_held)) => held = now_held,
                Some(Control::Stop) | None => {
                    peer.close();
                    // Let the close go out before the sockets do.
                    while let PeerOutput::Transmit(transmit) = peer.poll() {
                        send(&transmit, &sockets, &mut relay);
                    }
                    if let Some(relay) = relay.as_mut() {
                        if let Some(release) = relay.turn.release(Instant::now()) {
                            relay.to_server(&release);
                        }
                    }
                    return Ok(());
                }
            },
        }
    }
}

/// The next frame the camera's encoder has made, or never without one.
async fn next_encoded(encoding: &mut Option<Encoding>) -> Option<Encoded> {
    match encoding {
        Some(encoding) => encoding.packets.recv().await,
        None => std::future::pending().await,
    }
}

/// Sends what the connection has to send: from the relay's address, wrapped
/// for the TURN server; from a socket's, straight out of it.
fn send(
    transmit: &str0m::net::Transmit,
    sockets: &HashMap<SocketAddr, Arc<UdpSocket>>,
    relay: &mut Option<Relay>,
) {
    if let Some(relay) = relay
        .as_mut()
        .filter(|relay| transmit.source == relay.relayed)
    {
        let now = Instant::now();
        for packet in relay
            .turn
            .send(now, transmit.destination, &transmit.contents)
        {
            relay.to_server(&packet);
        }
    } else if let Some(socket) = sockets.get(&transmit.source) {
        let _ = socket.try_send_to(&transmit.contents, transmit.destination);
    }
}

/// A relay from the TURN server, through the first socket of the server's
/// address family, or why there is none.
async fn allocate(
    setup: &TurnSetup,
    sockets: &HashMap<SocketAddr, Arc<UdpSocket>>,
    inbound: &mut mpsc::Receiver<Inbound>,
) -> Result<Relay, String> {
    let Some((host, port)) = turn::server(&setup.url) else {
        return Err(format!(
            "\"{}\" is not a TURN server ircx can use",
            setup.url
        ));
    };
    let deadline = tokio::time::Instant::now() + ALLOCATE_FOR;
    let found = timeout_at(deadline, tokio::net::lookup_host((host.as_str(), port))).await;
    let servers: Vec<SocketAddr> = match found {
        Ok(Ok(found)) => found.collect(),
        _ => return Err(format!("the TURN server {host} could not be found")),
    };
    let Some((base, socket, server)) = sockets.iter().find_map(|(local, socket)| {
        let server = servers.iter().find(|s| s.is_ipv4() == local.is_ipv4())?;
        Some((*local, socket.clone(), *server))
    }) else {
        return Err(format!(
            "the TURN server {host} is not reachable from this network"
        ));
    };
    let mut turn = Turn::new(&setup.username, &setup.password);
    let _ = socket.send_to(&turn.allocate(Instant::now()), server).await;
    loop {
        let wait = (tokio::time::Instant::now() + Duration::from_millis(100)).min(deadline);
        match timeout_at(wait, inbound.recv()).await {
            Ok(Some(packet)) if packet.local == base && packet.source == server => {
                match turn.handle(Instant::now(), &packet.data) {
                    Handled::Send(request) => {
                        let _ = socket.send_to(&request, server).await;
                    }
                    Handled::Allocated { relayed, .. } => {
                        return Ok(Relay {
                            turn,
                            socket,
                            base,
                            server,
                            relayed,
                        })
                    }
                    Handled::Refused(why) => return Err(why),
                    Handled::Data(..) | Handled::Nothing => {}
                }
            }
            Ok(Some(_)) => {}
            Ok(None) => return Err("the call stopped".into()),
            Err(_) if tokio::time::Instant::now() >= deadline => {
                return Err("the TURN server did not answer".into())
            }
            Err(_) => {
                for packet in turn.tick(Instant::now())? {
                    let _ = socket.send_to(&packet, server).await;
                }
            }
        }
    }
}

/// What `server` says each socket's address is beyond a NAT, paired with the
/// socket's own, for those where the two differ. A server that cannot be
/// found or does not answer in time leaves the call with the local addresses,
/// which is what it would have had without one.
async fn ask_stun(
    server: &str,
    sockets: &HashMap<SocketAddr, Arc<UdpSocket>>,
    inbound: &mut mpsc::Receiver<Inbound>,
) -> Vec<(SocketAddr, SocketAddr)> {
    let Some((host, port)) = stun::server(server) else {
        warn!(%server, "not a STUN server this client can ask");
        return Vec::new();
    };
    let deadline = tokio::time::Instant::now() + ASK_STUN_FOR;
    let found = timeout_at(deadline, tokio::net::lookup_host((host.as_str(), port))).await;
    let servers: Vec<SocketAddr> = match found {
        Ok(Ok(found)) => found.collect(),
        _ => {
            warn!(%server, "the STUN server could not be found");
            return Vec::new();
        }
    };
    let mut asked = HashMap::new();
    for (local, socket) in sockets {
        let Some(to) = servers.iter().find(|s| s.is_ipv4() == local.is_ipv4()) else {
            continue;
        };
        let id = stun::transaction_id();
        if socket.send_to(&stun::request(&id), to).await.is_ok() {
            asked.insert(*local, id);
        }
    }
    let mut found = Vec::new();
    while !asked.is_empty() {
        // Nothing else can arrive yet: the other side has no address to send to.
        let Ok(Some(packet)) = timeout_at(deadline, inbound.recv()).await else {
            break;
        };
        let Some(id) = asked.get(&packet.local) else {
            continue;
        };
        if let Some(public) = stun::mapped(&packet.data, id) {
            asked.remove(&packet.local);
            if public != packet.local {
                found.push((public, packet.local));
            }
        }
    }
    if !asked.is_empty() {
        debug!(%server, unanswered = asked.len(), "the STUN server did not answer every socket");
    }
    found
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

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::*;
    use crate::handshake;

    /// A STUN server on this machine that says every socket is at
    /// 198.51.100.7, and the offer that comes of asking it.
    #[tokio::test]
    async fn offers_the_address_a_stun_server_reports() {
        let server = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let url = format!("stun:{}", server.local_addr().unwrap());
        tokio::spawn(async move {
            let mut buffer = [0; 100];
            while let Ok((read, from)) = server.recv_from(&mut buffer).await {
                let id: stun::TransactionId = buffer[8..read.min(20)].try_into().unwrap();
                let public = SocketAddr::new([198, 51, 100, 7].into(), from.port());
                let _ = server.send_to(&stun::success(&id, public), from).await;
            }
        });

        let (events, mut happened) = mpsc::unbounded_channel();
        let setup = CallSetup {
            id: "call".into(),
            offer: None,
            addresses: Addresses::Only(vec![Ipv4Addr::LOCALHOST.into()]),
            stun: Some(url),
            turn: None,
            relay_only: false,
            video: None,
        };
        let _media = start(setup, AudioPorts::pair().0, events);
        let Some(MediaEvent::Handshake { handshake, .. }) = happened.recv().await else {
            panic!("no handshake");
        };
        let sdp = handshake::offer(&handshake).unwrap().to_string();
        assert!(sdp.contains("198.51.100.7"), "{sdp}");
        assert!(sdp.contains("typ srflx"), "{sdp}");
        assert!(sdp.contains("typ host"), "{sdp}");
    }

    /// A server that never answers costs the call a moment, not the call.
    #[tokio::test]
    async fn goes_on_without_a_stun_server_that_does_not_answer() {
        let silent = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let (events, mut happened) = mpsc::unbounded_channel();
        let setup = CallSetup {
            id: "call".into(),
            offer: None,
            addresses: Addresses::Only(vec![Ipv4Addr::LOCALHOST.into()]),
            stun: Some(format!("stun:{}", silent.local_addr().unwrap())),
            turn: None,
            relay_only: false,
            video: None,
        };
        let asked = Instant::now();
        let _media = start(setup, AudioPorts::pair().0, events);
        let Some(MediaEvent::Handshake { handshake, .. }) = happened.recv().await else {
            panic!("no handshake");
        };
        assert!(asked.elapsed() >= ASK_STUN_FOR);
        let sdp = handshake::offer(&handshake).unwrap().to_string();
        assert!(!sdp.contains("srflx") && sdp.contains("typ host"), "{sdp}");
    }

    /// A TURN server on this machine that really relays: each client gets a
    /// socket of its own, and what reaches that socket is handed back as a
    /// Data indication.
    async fn relaying_server() -> SocketAddr {
        use crate::turn::tests::FakeServer;
        let server = Arc::new(UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap());
        let address = server.local_addr().unwrap();
        tokio::spawn(async move {
            let mut clients: HashMap<SocketAddr, (FakeServer, Arc<UdpSocket>)> = HashMap::new();
            let mut buffer = vec![0; 2000];
            while let Ok((read, client)) = server.recv_from(&mut buffer).await {
                let packet = &buffer[..read];
                if let std::collections::hash_map::Entry::Vacant(vacant) = clients.entry(client) {
                    let relay = Arc::new(UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap());
                    let fake = FakeServer::new(relay.local_addr().unwrap());
                    let (reader, back) = (relay.clone(), server.clone());
                    tokio::spawn(async move {
                        let mut buffer = vec![0; 2000];
                        while let Ok((read, peer)) = reader.recv_from(&mut buffer).await {
                            let indication = FakeServer::new(reader.local_addr().unwrap())
                                .indicate(peer, &buffer[..read]);
                            let _ = back.send_to(&indication, client).await;
                        }
                    });
                    vacant.insert((fake, relay));
                }
                let (fake, relay) = clients.get_mut(&client).unwrap();
                if let Some((peer, data)) = FakeServer::unwrap_send(packet) {
                    if fake.permitted.contains(&peer.ip()) {
                        let _ = relay.send_to(&data, peer).await;
                    }
                } else if let Some(answer) = fake.answer(packet, client) {
                    let _ = server.send_to(&answer, client).await;
                }
            }
        });
        address
    }

    fn relayed(id: &str, offer: Option<String>, server: SocketAddr, password: &str) -> CallSetup {
        CallSetup {
            id: id.into(),
            offer,
            addresses: Addresses::Only(vec![Ipv4Addr::LOCALHOST.into()]),
            stun: None,
            turn: Some(TurnSetup {
                url: format!("turn:{server}"),
                username: "sykk".into(),
                password: password.into(),
            }),
            relay_only: true,
            video: None,
        }
    }

    /// Both sides relay-only: neither offers an address of its own, and the
    /// call connects and carries sound through the relay.
    #[tokio::test]
    async fn a_relay_only_call_connects_through_turn() {
        let server = relaying_server().await;
        let (ports_a, mut ends_a) = AudioPorts::pair();
        let (ports_b, mut ends_b) = AudioPorts::pair();
        let (events_a, mut heard_a) = mpsc::unbounded_channel();
        let (events_b, mut heard_b) = mpsc::unbounded_channel();

        let media_a = start(relayed("a", None, server, "hunter2"), ports_a, events_a);
        let Some(MediaEvent::Handshake {
            handshake: offer, ..
        }) = heard_a.recv().await
        else {
            panic!("no offer");
        };
        let sdp = handshake::offer(&offer).unwrap().to_string();
        assert!(
            sdp.contains("typ relay") && !sdp.contains("typ host"),
            "{sdp}"
        );

        let _media_b = start(
            relayed("b", Some(offer), server, "hunter2"),
            ports_b,
            events_b,
        );
        let Some(MediaEvent::Handshake {
            handshake: answer, ..
        }) = heard_b.recv().await
        else {
            panic!("no answer");
        };
        media_a.complete(answer);

        let connected = async {
            let a = heard_a.recv().await;
            let b = heard_b.recv().await;
            (a, b)
        };
        let (a, b) = tokio::time::timeout(Duration::from_secs(10), connected)
            .await
            .expect("connected in time");
        assert!(matches!(a, Some(MediaEvent::Connected { .. })), "{a:?}");
        assert!(matches!(b, Some(MediaEvent::Connected { .. })), "{b:?}");

        // A second of a tone from A, and what reaches B's speaker.
        let mut heard = 0;
        for step in 0..100 {
            let tone: Vec<f32> = (0..FRAME)
                .map(|n| {
                    ((step * FRAME + n) as f32 * 440.0 * std::f32::consts::TAU / RATE as f32).sin()
                        * 0.5
                })
                .collect();
            ends_a.microphone.push_slice(&tone);
            tokio::time::sleep(Duration::from_millis(10)).await;
            heard += ends_b.speaker.pop_iter().count();
            ends_a.speaker.pop_iter().count();
        }
        assert!(
            heard > RATE as usize / 2,
            "only {heard} samples came through the relay"
        );
    }

    /// A refused login ends a relay-only call with a reason a person can act on.
    #[tokio::test]
    async fn a_relay_only_call_says_the_login_was_refused() {
        let server = relaying_server().await;
        let (events, mut heard) = mpsc::unbounded_channel();
        let _media = start(
            relayed("a", None, server, "wrong"),
            AudioPorts::pair().0,
            events,
        );
        match heard.recv().await {
            Some(MediaEvent::Failed { problem, .. }) => assert_eq!(
                problem.as_deref(),
                Some("the TURN server refused the username and password")
            ),
            other => panic!("{other:?}"),
        }
    }

    /// A video call on this machine: A sends a moving test pattern, and B
    /// decodes pictures of the call's size that look like it.
    #[cfg(feature = "video")]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_video_call_carries_pictures() {
        use crate::video::{test_pattern, FPS, HEIGHT, WIDTH};

        let link = |camera| {
            let (screen, shown) = mpsc::channel(8);
            (VideoLink { camera, screen }, shown)
        };
        let (camera_in, camera_out) = std::sync::mpsc::sync_channel(2);
        let (video_a, _shown_a) = link(Some(camera_out));
        let (video_b, mut shown_b) = link(None);
        let setup = |id: &str, offer, video| CallSetup {
            id: id.into(),
            offer,
            addresses: Addresses::Only(vec![Ipv4Addr::LOCALHOST.into()]),
            stun: None,
            turn: None,
            relay_only: false,
            video: Some(video),
        };
        let (events_a, mut heard_a) = mpsc::unbounded_channel();
        let (events_b, mut heard_b) = mpsc::unbounded_channel();
        let media_a = start(setup("a", None, video_a), AudioPorts::pair().0, events_a);
        let Some(MediaEvent::Handshake {
            handshake: offer, ..
        }) = heard_a.recv().await
        else {
            panic!("no offer");
        };
        assert!(handshake::offer(&offer)
            .unwrap()
            .to_string()
            .contains("VP8"));
        let _media_b = start(
            setup("b", Some(offer), video_b),
            AudioPorts::pair().0,
            events_b,
        );
        let Some(MediaEvent::Handshake {
            handshake: answer, ..
        }) = heard_b.recv().await
        else {
            panic!("no answer");
        };
        media_a.complete(answer);

        std::thread::spawn(move || {
            for step in 0.. {
                if camera_in.send(test_pattern(WIDTH, HEIGHT, step)).is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(1000 / u64::from(FPS)));
            }
        });
        let mut shown = Vec::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while shown.len() < 24 {
            match tokio::time::timeout_at(deadline, shown_b.recv()).await {
                Ok(Some(frame)) => shown.push(frame),
                _ => break,
            }
        }
        assert!(shown.len() >= 24, "only {} pictures arrived", shown.len());
        let last = shown.last().unwrap();
        assert_eq!((last.width, last.height), (WIDTH, HEIGHT));
        let expected = test_pattern(WIDTH, HEIGHT, 0).brightness();
        assert!(
            last.brightness().abs_diff(expected) < 12,
            "{} against {expected}",
            last.brightness()
        );
    }
}
