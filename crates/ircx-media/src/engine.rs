//! One call's media, running as a task: the sockets, a connection to each
//! peer, and the voice between them and the sound devices.

use std::collections::{HashMap, VecDeque};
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
use crate::video::{is_keyframe, Decoding, Encoded, Encoding, Frame, Shown};
use crate::voice::{Decoder, Voice, PACKET};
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

/// How long the other side has to send a keyframe before it is asked again.
const KEYFRAME_WITHIN: Duration = Duration::from_millis(500);

/// How long the other side's sound may be missing, while its other packets
/// still arrive, before it counts as a hold. A muted microphone sends silence
/// and a dropped connection sends nothing at all, so neither is taken for one.
const HELD_AFTER: Duration = Duration::from_secs(1);

/// How long a microphone may give nothing before silence is sent for it, so
/// that one unplugged is not taken for a hold at the other end.
const MICROPHONE_DRY_AFTER: Duration = Duration::from_millis(300);

/// How much audio each ring buffer holds: half a second.
const BUFFERED: usize = RATE as usize / 2;

/// How far ahead of the speaker the mix may run.
const AHEAD: usize = RATE as usize / 10;

/// How much of one peer's sound may wait to be mixed before the oldest goes.
const MOST_HEARD: usize = RATE as usize / 5;

/// How long a peer's sound may run ahead of another's before it is mixed
/// without it.
const JITTER: usize = FRAME * 6;

/// A peer heard within this long is still sending, and the mix waits for it.
const SENDING_WITHIN: Duration = Duration::from_millis(100);

/// The most peers in one call: a room of five.
const MOST_PEERS: usize = 4;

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

/// A video call's pictures: the camera's frames in, everyone else's out.
pub struct VideoLink {
    /// Frames to send, already the call's size; `None` with the camera off.
    pub camera: Option<std::sync::mpsc::Receiver<Frame>>,
    /// The other side's frames, decoded, each with whose it is. One the
    /// window is not ready for is dropped, never queued.
    pub screen: mpsc::Sender<Shown>,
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
    /// This side's handshake for one peer, for IRC to carry.
    Handshake {
        id: String,
        peer: String,
        handshake: String,
    },
    Connected {
        id: String,
        peer: String,
    },
    /// A peer put the call on hold, or took it off.
    PeerHeld {
        id: String,
        peer: String,
        held: bool,
    },
    /// Who is talking changed: this side, and the peers that are.
    Speaking {
        id: String,
        own: bool,
        peers: Vec<String>,
    },
    /// A peer closed its connection: a hang-up.
    Closed {
        id: String,
        peer: String,
    },
    /// A peer's connection never came up, or went and did not come back.
    /// With no peer, the whole call's media failed.
    Failed {
        id: String,
        peer: Option<String>,
        why: String,
        /// Why, in words for the person calling, where it is something they
        /// can act on: a TURN login that was refused, say.
        problem: Option<String>,
    },
}
/// The call's ends of the sound, as 48 kHz mono samples.
pub struct AudioPorts {
    pub(crate) microphone: HeapCons<f32>,
    pub(crate) speaker: HeapProd<f32>,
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
    AddPeer(String, Option<String>),
    RemovePeer(String),
    Complete(String, String),
    Camera(Option<std::sync::mpsc::Receiver<Frame>>),
    Muted(bool),
    Held(bool),
    Deafened(bool),
    Stop,
}

/// A running call's media. Dropping it ends the media.
pub struct CallMedia {
    control: mpsc::UnboundedSender<Control>,
}

impl CallMedia {
    /// Connects to one more peer. `None` offers, and the offer comes back as
    /// a handshake; `Some` answers the peer's offer.
    pub fn add_peer(&self, key: String, offer: Option<String>) {
        let _ = self.control.send(Control::AddPeer(key, offer));
    }

    /// Hangs up on one peer; the rest stay.
    pub fn remove_peer(&self, key: String) {
        let _ = self.control.send(Control::RemovePeer(key));
    }

    /// A peer's answer to this side's offer.
    pub fn complete(&self, key: String, answer: String) {
        let _ = self.control.send(Control::Complete(key, answer));
    }

    pub fn set_muted(&self, muted: bool) {
        let _ = self.control.send(Control::Muted(muted));
    }

    /// A camera's frames to send from now on, or `None` to stop sending
    /// pictures. Nothing in a call that is not a video call.
    pub fn set_camera(&self, camera: Option<std::sync::mpsc::Receiver<Frame>>) {
        let _ = self.control.send(Control::Camera(camera));
    }

    /// Held, nothing is sent or played; the connections stay up.
    /// Deafened, nobody is played; what this side says still goes out.
    pub fn set_deafened(&self, deafened: bool) {
        let _ = self.control.send(Control::Deafened(deafened));
    }

    pub fn set_held(&self, held: bool) {
        let _ = self.control.send(Control::Held(held));
    }
}

impl Drop for CallMedia {
    fn drop(&mut self) {
        let _ = self.control.send(Control::Stop);
    }
}

/// Starts a call's media on the current Tokio runtime, with no peers yet.
/// How it goes comes back on `events`.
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
                peer: None,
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

enum Gone {
    HungUp,
    Failed(String),
}

/// One peer of the call: its connection, its sound, and how it is doing.
struct Member {
    key: String,
    peer: Peer,
    voice: Decoder,
    started: Instant,
    connected: bool,
    held: bool,
    /// When the peer was last heard speaking, and last heard at all.
    last_sound: Option<Instant>,
    last_packet: Instant,
    lost_since: Option<Instant>,
    asked_for_keyframe: Option<Instant>,
    pictures: Option<Decoding>,
    /// A frame only makes sense after the ones before it: after any were
    /// left out, nothing goes to this peer until the next keyframe.
    send_from_keyframe: bool,
    /// Decoded sound waiting to be mixed.
    heard: VecDeque<f32>,
    gone: Option<Gone>,
}

impl Member {
    fn new(
        key: String,
        peer: Peer,
        now: Instant,
        screen: Option<&mpsc::Sender<Shown>>,
    ) -> Result<Self, MediaError> {
        Ok(Self {
            pictures: screen.map(|screen| Decoding::start(key.clone(), screen.clone())),
            send_from_keyframe: true,
            key,
            peer,
            voice: Decoder::new()?,
            started: now,
            connected: false,
            held: false,
            last_sound: None,
            last_packet: now,
            lost_since: None,
            asked_for_keyframe: None,
            heard: VecDeque::new(),
            gone: None,
        })
    }

    fn hear(&mut self, decoded: &[f32]) {
        self.heard.extend(decoded);
        let over = self.heard.len().saturating_sub(MOST_HEARD);
        self.heard.drain(..over);
    }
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

    let (mut encoding, screen) = match setup.video {
        Some(link) => (link.camera.map(Encoding::start), Some(link.screen)),
        None => (None, None),
    };
    let video = screen.is_some();
    let mut voice = Voice::new()?;
    let mut members: Vec<Member> = Vec::new();
    let mut held = false;
    let mut deafened = false;
    let mut speaking = (false, Vec::new());
    let mut microphone_gave = Instant::now();
    let mut frame = [0.0; FRAME];
    let mut clock = interval(Duration::from_millis(10));
    clock.set_missed_tick_behavior(MissedTickBehavior::Skip);

    loop {
        let mut wake = Instant::now() + Duration::from_secs(1);
        for member in &mut members {
            let outcome = loop {
                match member.peer.poll() {
                    PeerOutput::Timeout(at) => break Ok(at),
                    PeerOutput::Transmit(transmit) => send(&transmit, &sockets, &mut relay),
                    PeerOutput::Connected => {
                        if !member.connected {
                            member.connected = true;
                            if let Some(encoding) = &encoding {
                                encoding.want_keyframe();
                            }
                            let _ = events.send(MediaEvent::Connected {
                                id: id.clone(),
                                peer: member.key.clone(),
                            });
                        }
                    }
                    PeerOutput::Ice(state) => {
                        debug!(call = %id, peer = %member.key, ?state, "call connection");
                        member.lost_since = match state {
                            IceConnectionState::Disconnected => {
                                member.lost_since.or(Some(Instant::now()))
                            }
                            _ => None,
                        };
                    }
                    PeerOutput::Audio(packet) => {
                        member.last_sound = Some(Instant::now());
                        if member.held {
                            member.held = false;
                            let _ = events.send(MediaEvent::PeerHeld {
                                id: id.clone(),
                                peer: member.key.clone(),
                                held: false,
                            });
                        }
                        if !held {
                            let decoded = member.voice.decode(&packet);
                            if !deafened {
                                member.hear(&decoded);
                            }
                        }
                    }
                    PeerOutput::Video { frame, follows } => {
                        let Some(pictures) = member.pictures.as_ref().filter(|_| !held) else {
                            continue;
                        };
                        let now = Instant::now();
                        if is_keyframe(&frame) {
                            member.asked_for_keyframe = None;
                        } else if !follows && member.asked_for_keyframe.is_none() {
                            member.peer.request_keyframe();
                            member.asked_for_keyframe = Some(now);
                        }
                        match member.asked_for_keyframe {
                            None => pictures.decode(frame),
                            Some(asked) if now.duration_since(asked) > KEYFRAME_WITHIN => {
                                member.peer.request_keyframe();
                                member.asked_for_keyframe = Some(now);
                            }
                            Some(_) => {}
                        }
                    }
                    PeerOutput::KeyframeWanted => {
                        if let Some(encoding) = &encoding {
                            encoding.want_keyframe();
                        }
                    }
                    PeerOutput::HungUp => break Err(Gone::HungUp),
                    PeerOutput::Closed => break Err(Gone::Failed("the connection closed".into())),
                }
            };
            match outcome {
                Ok(at) => wake = wake.min(at),
                Err(gone) => member.gone = Some(gone),
            }
        }
        part(&mut members, &id, events);
        mix(&mut members, &mut voice, &mut audio.speaker);

        tokio::select! {
            _ = sleep_until(wake.into()) => {
                let now = Instant::now();
                members.iter_mut().for_each(|member| member.peer.tick(now));
            }
            Some(packet) = inbound.recv() => {
                let now = Instant::now();
                let from_server = relay
                    .as_mut()
                    .filter(|relay| packet.local == relay.base && packet.source == relay.server);
                match from_server {
                    Some(relay) => match relay.turn.handle(now, &packet.data) {
                        Handled::Data(from, data) => {
                            receive(&mut members, now, from, relay.relayed, &data);
                        }
                        Handled::Send(request) => relay.to_server(&request),
                        Handled::Refused(why) if relay_only => return Err(MediaError::Relay(why)),
                        Handled::Refused(why) => warn!(%why, "the TURN server stopped relaying"),
                        Handled::Allocated { .. } | Handled::Nothing => {}
                    },
                    None => receive(&mut members, now, packet.source, packet.local, &packet.data),
                }
            }
            encoded = next_encoded(&mut encoding) => match encoded {
                Some(encoded) => {
                    let keyframe = is_keyframe(&encoded.data);
                    for member in &mut members {
                        if !member.connected || held {
                            member.send_from_keyframe = true;
                        } else if !member.send_from_keyframe || keyframe {
                            member.send_from_keyframe = false;
                            member.peer.send_video(Instant::now(), &encoded.data, encoded.time);
                        }
                    }
                }
                // The camera went: no pictures until another is set.
                None => encoding = None,
            },
            _ = clock.tick() => {
                let now = Instant::now();
                for member in &mut members {
                    if member.pictures.as_ref().is_some_and(Decoding::wants_keyframe) {
                        member.peer.request_keyframe();
                    }
                }
                if let Some(encoding) = &encoding {
                    encoding.set_peers(members.iter().filter(|member| member.connected).count());
                }
                let connected = members.iter().any(|member| member.connected);
                loop {
                    let gave = audio.microphone.occupied_len() >= FRAME;
                    if gave {
                        audio.microphone.pop_slice(&mut frame);
                        microphone_gave = now;
                    } else if now.duration_since(microphone_gave) > MICROPHONE_DRY_AFTER {
                        // One frame a tick, which is how fast they are due,
                        // and no making up for a computer that was asleep.
                        microphone_gave = (microphone_gave + Duration::from_millis(10))
                            .max(now - MICROPHONE_DRY_AFTER - Duration::from_millis(50));
                    } else {
                        break;
                    }
                    if held || !(gave || connected) {
                        continue;
                    }
                    let packet = match gave {
                        true => voice.capture(&frame),
                        false => voice.silence(),
                    };
                    if let Some(packet) = packet {
                        for member in members.iter_mut().filter(|member| member.connected) {
                            member.peer.send_audio(now, &packet, PACKET);
                        }
                    }
                }
                let talking = (
                    connected && !held && voice.own_speech.talking(now),
                    members
                        .iter()
                        .filter(|member| member.connected && !held && member.voice.speech.talking(now))
                        .map(|member| member.key.clone())
                        .collect::<Vec<_>>(),
                );
                if talking != speaking {
                    speaking = talking.clone();
                    let (own, peers) = talking;
                    let _ = events.send(MediaEvent::Speaking { id: id.clone(), own, peers });
                }
                for member in &mut members {
                    let silent = member.last_sound.is_some_and(|sound| {
                        member.last_packet.saturating_duration_since(sound) > HELD_AFTER
                    });
                    if silent && !member.held {
                        member.held = true;
                        let _ = events.send(MediaEvent::PeerHeld {
                            id: id.clone(),
                            peer: member.key.clone(),
                            held: true,
                        });
                    }
                    if !member.connected && now.duration_since(member.started) > CONNECT_FOR {
                        member.gone = Some(Gone::Failed("no way through to the other side".into()));
                    }
                    if member.lost_since.is_some_and(|since| now.duration_since(since) > LOST_FOR) {
                        member.gone = Some(Gone::Failed("the connection dropped".into()));
                    }
                    member.peer.tick(now);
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
                part(&mut members, &id, events);
            }
            command = commands.recv() => match command {
                Some(Control::AddPeer(key, offer)) => {
                    let refused = if members.iter().any(|member| member.key == key) {
                        Some("that peer is in the call already")
                    } else if members.len() >= MOST_PEERS {
                        Some("the call is full")
                    } else {
                        None
                    };
                    let now = Instant::now();
                    let made = match (refused, &offer) {
                        (Some(why), _) => Err(MediaError::Setup(why.into())),
                        (None, None) => Peer::offer(now, &candidates, video),
                        (None, Some(offer)) => Peer::answer(now, &candidates, offer),
                    };
                    match made {
                        Ok((peer, handshake)) => {
                            members.push(Member::new(key.clone(), peer, now, screen.as_ref())?);
                            let _ = events.send(MediaEvent::Handshake {
                                id: id.clone(),
                                peer: key,
                                handshake,
                            });
                        }
                        Err(error) => {
                            let _ = events.send(MediaEvent::Failed {
                                id: id.clone(),
                                peer: Some(key),
                                why: error.to_string(),
                                problem: None,
                            });
                        }
                    }
                }
                Some(Control::RemovePeer(key)) => {
                    if let Some(at) = members.iter().position(|member| member.key == key) {
                        let mut member = members.remove(at);
                        close(&mut member.peer, &sockets, &mut relay);
                    }
                }
                Some(Control::Complete(key, answer)) => {
                    if let Some(member) = members.iter_mut().find(|member| member.key == key) {
                        if let Err(error) = member.peer.complete(&answer) {
                            member.gone = Some(Gone::Failed(error.to_string()));
                        }
                    }
                    part(&mut members, &id, events);
                }
                Some(Control::Muted(muted)) => voice.muted = muted,
                Some(Control::Deafened(now_deafened)) => deafened = now_deafened,
                Some(Control::Camera(camera)) => encoding = camera.map(Encoding::start),
                Some(Control::Held(now_held)) => {
                    if held && !now_held {
                        if let Some(encoding) = &encoding {
                            encoding.want_keyframe();
                        }
                        for member in members.iter_mut().filter(|member| member.pictures.is_some()) {
                            member.peer.request_keyframe();
                            member.asked_for_keyframe = Some(Instant::now());
                        }
                    }
                    held = now_held;
                }
                Some(Control::Stop) | None => {
                    for member in &mut members {
                        close(&mut member.peer, &sockets, &mut relay);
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

/// Hands a packet to the peer whose connection it belongs to.
fn receive(
    members: &mut [Member],
    now: Instant,
    source: SocketAddr,
    destination: SocketAddr,
    data: &[u8],
) {
    for member in members {
        if member.peer.receive(now, source, destination, data) {
            member.last_packet = now;
            return;
        }
    }
}

/// Lets go of the peers that hung up or failed, and says so.
fn part(members: &mut Vec<Member>, id: &str, events: &mpsc::UnboundedSender<MediaEvent>) {
    members.retain(|member| {
        let Some(gone) = &member.gone else {
            return true;
        };
        let (id, peer) = (id.to_string(), member.key.clone());
        let _ = events.send(match gone {
            Gone::HungUp => MediaEvent::Closed { id, peer },
            Gone::Failed(why) => MediaEvent::Failed {
                id,
                peer: Some(peer),
                why: why.clone(),
                problem: None,
            },
        });
        false
    });
}

/// Sums every peer's sound into the speaker, a frame at a time. A frame
/// waits for each peer still sending, but no longer than `JITTER` allows. The
/// echo canceller hears the mix.
fn mix(members: &mut [Member], voice: &mut Voice, speaker: &mut HeapProd<f32>) {
    let now = Instant::now();
    while speaker.occupied_len() < AHEAD {
        let ready = |member: &Member| member.heard.len() >= FRAME;
        let sending = |member: &Member| {
            !member.held
                && member
                    .last_sound
                    .is_some_and(|sound| now.duration_since(sound) < SENDING_WITHIN)
        };
        let all_in = members.iter().any(ready)
            && members
                .iter()
                .all(|member| ready(member) || !sending(member));
        let overdue = members.iter().any(|member| member.heard.len() >= JITTER);
        if !(all_in || overdue) {
            return;
        }
        let mut mixed = [0.0f32; FRAME];
        for member in members.iter_mut().filter(|member| ready(member)) {
            for (out, sample) in mixed.iter_mut().zip(member.heard.drain(..FRAME)) {
                *out += sample;
            }
        }
        mixed
            .iter_mut()
            .for_each(|sample| *sample = sample.clamp(-1.0, 1.0));
        voice.render(&mixed);
        speaker.push_slice(&mixed);
    }
}

/// Says goodbye to a peer, and lets the close go out before anything else.
fn close(
    peer: &mut Peer,
    sockets: &HashMap<SocketAddr, Arc<UdpSocket>>,
    relay: &mut Option<Relay>,
) {
    peer.close();
    loop {
        match peer.poll() {
            PeerOutput::Transmit(transmit) => send(&transmit, sockets, relay),
            PeerOutput::Timeout(_) | PeerOutput::Closed => break,
            _ => {}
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

/// A relay from the TURN server, or why there is none. A computer has sockets
/// that cannot reach it, such as a virtual machine's network, so the first
/// request goes out of every one of the right address family. It is unsigned,
/// and asks for nothing yet: the socket the server answers first is the one
/// that signs in and gets the relay.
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
    let mut asking: Vec<(SocketAddr, Arc<UdpSocket>, SocketAddr, Turn)> = Vec::new();
    for (local, socket) in sockets {
        let Some(server) = servers.iter().find(|s| s.is_ipv4() == local.is_ipv4()) else {
            continue;
        };
        let mut turn = Turn::new(&setup.username, &setup.password);
        let request = turn.allocate(Instant::now());
        if socket.send_to(&request, server).await.is_ok() {
            asking.push((*local, socket.clone(), *server, turn));
        }
    }
    if asking.is_empty() {
        return Err(format!(
            "the TURN server {host} is not reachable from this network"
        ));
    }
    loop {
        let wait = (tokio::time::Instant::now() + Duration::from_millis(100)).min(deadline);
        match timeout_at(wait, inbound.recv()).await {
            Ok(Some(packet)) => {
                let Some(at) = asking.iter().position(|(base, _, server, _)| {
                    packet.local == *base && packet.source == *server
                }) else {
                    continue;
                };
                let (_, socket, server, turn) = &mut asking[at];
                match turn.handle(Instant::now(), &packet.data) {
                    Handled::Send(request) => {
                        let _ = socket.send_to(&request, *server).await;
                        // This one gets through; the rest are not needed.
                        asking = vec![asking.swap_remove(at)];
                    }
                    Handled::Allocated { relayed, .. } => {
                        let (base, socket, server, turn) = asking.swap_remove(at);
                        return Ok(Relay {
                            turn,
                            socket,
                            base,
                            server,
                            relayed,
                        });
                    }
                    Handled::Refused(why) => return Err(why),
                    Handled::Data(..) | Handled::Nothing => {}
                }
            }
            Ok(None) => return Err("the call stopped".into()),
            Err(_) if tokio::time::Instant::now() >= deadline => {
                return Err("the TURN server did not answer".into())
            }
            Err(_) => {
                for (_, socket, server, turn) in &mut asking {
                    for packet in turn.tick(Instant::now())? {
                        let _ = socket.send_to(&packet, *server).await;
                    }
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

    const PEER: &str = "peer";

    /// A call of one peer, as a 1:1 call is.
    fn start(
        (setup, offer): (CallSetup, Option<String>),
        audio: AudioPorts,
        events: mpsc::UnboundedSender<MediaEvent>,
    ) -> CallMedia {
        let media = super::start(setup, audio, events);
        media.add_peer(PEER.into(), offer);
        media
    }

    /// Held by each test that runs a whole call against the clock. A debug
    /// build's sound processing is slow enough that two at once, on a machine
    /// with few cores, make each other late.
    static ONE_CALL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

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
            addresses: Addresses::Only(vec![Ipv4Addr::LOCALHOST.into()]),
            stun: Some(url),
            turn: None,
            relay_only: false,
            video: None,
        };
        let _media = start((setup, None), AudioPorts::pair().0, events);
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
            addresses: Addresses::Only(vec![Ipv4Addr::LOCALHOST.into()]),
            stun: Some(format!("stun:{}", silent.local_addr().unwrap())),
            turn: None,
            relay_only: false,
            video: None,
        };
        let asked = Instant::now();
        let _media = start((setup, None), AudioPorts::pair().0, events);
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

    fn relayed(
        id: &str,
        offer: Option<String>,
        server: SocketAddr,
        password: &str,
    ) -> (CallSetup, Option<String>) {
        let setup = CallSetup {
            id: id.into(),
            addresses: Addresses::Only(vec![Ipv4Addr::LOCALHOST.into()]),
            stun: None,
            turn: Some(TurnSetup {
                url: format!("turn:{server}"),
                username: "sykk".into(),
                password: password.into(),
            }),
            relay_only: true,
            video: None,
        };
        (setup, offer)
    }

    /// An answer or an offer as it comes out of the media.
    async fn handshake_of(heard: &mut mpsc::UnboundedReceiver<MediaEvent>) -> String {
        match heard.recv().await {
            Some(MediaEvent::Handshake { handshake, .. }) => handshake,
            other => panic!("{other:?}"),
        }
    }

    /// Hanging up reaches the other side over the call's own connection, and
    /// long before it would have been given up as lost.
    #[tokio::test]
    async fn hanging_up_tells_the_other_side() {
        let setup = |id: &str, offer| {
            (
                CallSetup {
                    id: id.into(),
                    addresses: Addresses::Only(vec![Ipv4Addr::LOCALHOST.into()]),
                    stun: None,
                    turn: None,
                    relay_only: false,
                    video: None,
                },
                offer,
            )
        };
        let (events_a, mut heard_a) = mpsc::unbounded_channel();
        let (events_b, mut heard_b) = mpsc::unbounded_channel();
        let media_a = start(setup("a", None), AudioPorts::pair().0, events_a);
        let offer = handshake_of(&mut heard_a).await;
        let _media_b = start(setup("b", Some(offer)), AudioPorts::pair().0, events_b);
        media_a.complete(PEER.into(), handshake_of(&mut heard_b).await);
        for heard in [&mut heard_a, &mut heard_b] {
            let event = tokio::time::timeout(Duration::from_secs(10), heard.recv()).await;
            assert!(matches!(event, Ok(Some(MediaEvent::Connected { .. }))));
        }

        drop(media_a);
        let told = tokio::time::timeout(Duration::from_secs(3), heard_b.recv()).await;
        assert!(
            matches!(told, Ok(Some(MediaEvent::Closed { .. }))),
            "{told:?}"
        );
    }

    /// A socket that gets no answer does not cost the call its relay.
    #[tokio::test]
    async fn the_relay_comes_through_whichever_socket_reaches_the_server() {
        let server = relaying_server().await;
        // All but one take packets and never hear back.
        let mut sockets = HashMap::new();
        let (sender, mut inbound) = mpsc::channel(16);
        for deaf in [true, false, true, true] {
            let socket = Arc::new(UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap());
            let local = socket.local_addr().unwrap();
            sockets.insert(local, socket.clone());
            let sender = sender.clone();
            tokio::spawn(async move {
                let mut buffer = vec![0; 2000];
                while let Ok((read, source)) = socket.recv_from(&mut buffer).await {
                    let data = buffer[..read].to_vec();
                    if !deaf {
                        let _ = sender
                            .send(Inbound {
                                local,
                                source,
                                data,
                            })
                            .await;
                    }
                }
            });
        }
        let setup = TurnSetup {
            url: format!("turn:{server}"),
            username: "sykk".into(),
            password: "hunter2".into(),
        };
        let relay = allocate(&setup, &sockets, &mut inbound).await;
        assert!(relay.is_ok(), "{:?}", relay.err());
    }

    /// Both sides relay-only: neither offers an address of its own, and the
    /// call connects and carries sound through the relay.
    #[tokio::test]
    async fn a_relay_only_call_connects_through_turn() {
        let _alone = ONE_CALL.lock().await;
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
        media_a.complete(PEER.into(), answer);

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

    /// A talks, and both sides know it is A; then nobody does.
    #[tokio::test]
    async fn both_sides_see_who_is_talking() {
        let _alone = ONE_CALL.lock().await;
        let setup = |id: &str, offer| {
            (
                CallSetup {
                    id: id.into(),
                    addresses: Addresses::Only(vec![Ipv4Addr::LOCALHOST.into()]),
                    stun: None,
                    turn: None,
                    relay_only: false,
                    video: None,
                },
                offer,
            )
        };
        let (ports_a, mut ends_a) = AudioPorts::pair();
        let (ports_b, _ends_b) = AudioPorts::pair();
        let (events_a, mut heard_a) = mpsc::unbounded_channel();
        let (events_b, mut heard_b) = mpsc::unbounded_channel();
        let media_a = start(setup("a", None), ports_a, events_a);
        let Some(MediaEvent::Handshake { handshake, .. }) = heard_a.recv().await else {
            panic!("no offer");
        };
        let _media_b = start(setup("b", Some(handshake)), ports_b, events_b);
        let Some(MediaEvent::Handshake { handshake, .. }) = heard_b.recv().await else {
            panic!("no answer");
        };
        media_a.complete(PEER.into(), handshake);
        for heard in [&mut heard_a, &mut heard_b] {
            assert!(matches!(
                heard.recv().await,
                Some(MediaEvent::Connected { .. })
            ));
        }

        // Swelling and fading at a syllable's pace, as noise suppression
        // takes a steady tone away.
        // Paced by the clock, as a microphone is, however slow the machine.
        let started = Instant::now();
        for step in 0..120 {
            let due = started + Duration::from_millis(10) * step as u32;
            sleep_until(due.into()).await;
            let voice: Vec<f32> = (0..FRAME)
                .map(|n| {
                    let time = (step * FRAME + n) as f32 / RATE as f32;
                    let turn = std::f32::consts::TAU * time;
                    let syllable = (turn * 4.0).sin().max(0.0);
                    (1..12)
                        .map(|k| (turn * 140.0 * k as f32).sin() / k as f32)
                        .sum::<f32>()
                        * syllable
                        * 0.2
                })
                .collect();
            ends_a.microphone.push_slice(&voice);
        }

        // Who, and that it ends. A slow machine may hear pauses in between;
        // how long one may be is the detector's own test.
        for (heard, talker) in [(&mut heard_a, (true, false)), (&mut heard_b, (false, true))] {
            let mut said = Vec::new();
            while let Ok(Some(event)) =
                tokio::time::timeout(Duration::from_secs(2), heard.recv()).await
            {
                match event {
                    MediaEvent::Speaking { own, peers, .. } => said.push((own, !peers.is_empty())),
                    // A machine that stalls for a second looks like a hold.
                    MediaEvent::PeerHeld { .. } => {}
                    other => panic!("{other:?}"),
                }
            }
            assert_eq!(said.first(), Some(&talker), "{said:?}");
            assert_eq!(said.last(), Some(&(false, false)), "{said:?}");
            let quiet_or_them = |now: &(bool, bool)| *now == talker || *now == (false, false);
            assert!(said.iter().all(quiet_or_them), "{said:?}");
        }
    }

    /// Neither side has a microphone that gives anything, which is not a hold.
    /// A real one is noticed by the other side, and so is its end.
    #[tokio::test]
    async fn the_other_side_notices_a_hold() {
        let _alone = ONE_CALL.lock().await;
        let setup = |id: &str, offer| {
            (
                CallSetup {
                    id: id.into(),
                    addresses: Addresses::Only(vec![Ipv4Addr::LOCALHOST.into()]),
                    stun: None,
                    turn: None,
                    relay_only: false,
                    video: None,
                },
                offer,
            )
        };
        let (ports_a, _ends_a) = AudioPorts::pair();
        let (ports_b, _ends_b) = AudioPorts::pair();
        let (events_a, mut heard_a) = mpsc::unbounded_channel();
        let (events_b, mut heard_b) = mpsc::unbounded_channel();
        let media_a = start(setup("a", None), ports_a, events_a);
        let Some(MediaEvent::Handshake { handshake, .. }) = heard_a.recv().await else {
            panic!("no offer");
        };
        let _media_b = start(setup("b", Some(handshake)), ports_b, events_b);
        let Some(MediaEvent::Handshake { handshake, .. }) = heard_b.recv().await else {
            panic!("no answer");
        };
        media_a.complete(PEER.into(), handshake);
        assert!(matches!(
            heard_b.recv().await,
            Some(MediaEvent::Connected { .. })
        ));

        let within = |seconds| Duration::from_secs(seconds);
        let early = tokio::time::timeout(within(3), heard_b.recv()).await;
        assert!(early.is_err(), "{early:?}");

        for held in [true, false, true, false] {
            media_a.set_held(held);
            let noticed = tokio::time::timeout(within(6), heard_b.recv()).await;
            let expected = MediaEvent::PeerHeld {
                id: "b".into(),
                peer: PEER.into(),
                held,
            };
            assert_eq!(noticed.expect("noticed in time"), Some(expected));
        }
        // The side that held heard the other one all along.
        while let Ok(event) = heard_a.try_recv() {
            assert!(matches!(event, MediaEvent::Connected { .. }), "{event:?}");
        }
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
        let _alone = ONE_CALL.lock().await;
        use crate::video::{test_pattern, FPS, HEIGHT, WIDTH};

        let link = |camera| {
            let (screen, shown) = mpsc::channel(8);
            (VideoLink { camera, screen }, shown)
        };
        let (camera_in, camera_out) = std::sync::mpsc::sync_channel(2);
        let (video_a, _shown_a) = link(Some(camera_out));
        let (video_b, mut shown_b) = link(None);
        let setup = |id: &str, offer, video| {
            (
                CallSetup {
                    id: id.into(),
                    addresses: Addresses::Only(vec![Ipv4Addr::LOCALHOST.into()]),
                    stun: None,
                    turn: None,
                    relay_only: false,
                    video: Some(video),
                },
                offer,
            )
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
        let media_b = start(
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
        media_a.complete(PEER.into(), answer);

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
                Ok(Some(picture)) => shown.push(picture.frame),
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

        // Resuming from a hold on either side starts again with a keyframe,
        // well before the encoder's next one of its own, three seconds apart.
        for media in [&media_a, &media_b] {
            media.set_held(true);
            tokio::time::sleep(Duration::from_millis(400)).await;
            while shown_b.try_recv().is_ok() {}
            media.set_held(false);
            let resumed = tokio::time::timeout(Duration::from_millis(1500), shown_b.recv()).await;
            let picture = resumed.expect("pictures again").expect("a picture");
            assert!(picture.frame.brightness().abs_diff(expected) < 12);
        }
    }
}
