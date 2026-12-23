//! What this session does about a voice or video call with one other person.
//!
//! Every decision is made here against session state and comes out as
//! `Action`s, the way transfers are, so a script can drive the protocol in a
//! test. `crate::call` is the wire format. The media is somebody else's: an
//! `Action::PrepareCall` asks for this end's handshake and `call_handshake`
//! brings it back, and `call_connected` or `call_failed` says how it went.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ircx_ipc::{
    Call, CallDirection, CallEndReason, CallMedia, CallState, CallTrust, CommandOutcome, IrcxEvent,
    MessageKind, MessageSource, Sender,
};
use ircx_proto::{Message, MessageBuilder};
use ircx_store::KnownKey;
use uuid::Uuid;

use crate::call::{self, Signal};
use crate::identity::{self, Identity};
use crate::message::now;
use crate::session::{Action, SessionState};

/// How long a call rings before the caller gives up.
const RING_FOR: Duration = Duration::from_secs(30);

/// How long an incoming call is offered. Longer than `RING_FOR`, so the
/// caller's hang-up is normally what ends it.
const OFFER_FOR: Duration = Duration::from_secs(45);

/// How long an answered call may take to connect.
const CONNECT_FOR: Duration = Duration::from_secs(20);

/// How many ended calls are remembered.
const REMEMBERED: usize = 50;

pub(crate) struct CallRecord {
    pub(crate) call: Call,
    /// The other side's nick, folded, so a line is matched to the person it
    /// has to have come from.
    peer: String,
    /// When the state it is in runs out, for the states that can.
    deadline: Option<Instant>,
    connected_at: Option<Instant>,
    /// The media was asked for, so there is something to tear down.
    prepared: bool,
    /// The other end's handshake was handed on, so a repeat is dropped.
    connecting: bool,
    camera_problem: Option<String>,
    /// The identity key the other end's handshake was sealed with.
    pub(crate) peer_key: Option<Vec<u8>>,
}

/// A handshake checked against the key its sender presented before.
pub(crate) enum Unsealed {
    Open {
        packed: String,
        key: Vec<u8>,
        trust: CallTrust,
    },
    /// Sealed by a key other than the verified one: refused.
    Changed { key: Vec<u8> },
    /// Not sealed, or the seal does not hold: dropped like any unreadable line.
    Broken,
}

impl CallRecord {
    fn live(&self) -> bool {
        self.call.state != CallState::Ended
    }

    /// Answered and not yet over: the media is the call's, not IRC's.
    fn connected(&self) -> bool {
        matches!(
            self.call.state,
            CallState::Connecting | CallState::Active | CallState::OnHold
        )
    }
}

impl SessionState {
    /// What signs this end's handshakes, and the keys people on this network
    /// presented before, as the store holds them.
    pub fn set_call_identity(&mut self, identity: Arc<Identity>, keys: Vec<(String, KnownKey)>) {
        self.identity = Some(identity);
        let keys = keys
            .into_iter()
            .map(|(nick, key)| (self.fold(&nick), key))
            .collect();
        self.call_keys = keys;
    }

    /// Replaces the known keys with the store's, after the reader forgot
    /// somebody, and says again what each call's and link's key means.
    pub fn set_call_keys(&mut self, keys: Vec<(String, KnownKey)>) -> Vec<Action> {
        self.call_keys = keys
            .into_iter()
            .map(|(nick, key)| (self.fold(&nick), key))
            .collect();
        self.retrust();
        self.drain()
    }

    /// The reader compared the code with `nick` and it matched: the key their
    /// room link or latest call presented is the verified one from now on.
    pub fn verify_call_peer(&mut self, nick: &str) -> Vec<Action> {
        let folded = self.fold(nick);
        let from_call = self
            .calls
            .iter()
            .rev()
            .find(|record| record.peer == folded && record.peer_key.is_some())
            .and_then(|record| record.peer_key.clone());
        let from_room = self.room_key_of(&folded);
        let Some(key) = from_room.or(from_call) else {
            return self.drain();
        };
        let known = KnownKey {
            key: key.clone(),
            verified: true,
        };
        self.call_keys.insert(folded, known);
        self.actions.push(Action::VerifyCallKey {
            nick: nick.to_string(),
            key,
        });
        self.retrust();
        self.drain()
    }

    /// Weighs every call's and room link's key against the known keys again,
    /// telling the window of each that changed.
    fn retrust(&mut self) {
        for at in 0..self.calls.len() {
            let record = &self.calls[at];
            let Some(key) = record.peer_key.as_ref() else {
                continue;
            };
            let trust = identity::trust(self.call_keys.get(&record.peer), key);
            if record.call.trust != Some(trust) {
                self.calls[at].call.trust = Some(trust);
                self.emit_call(at);
            }
        }
        self.retrust_room();
    }

    /// This end's handshake for `id`, sealed. `None` without an identity.
    pub(crate) fn seal(&self, id: &str, packed: &str) -> Option<String> {
        let sealed = self.identity.as_ref()?.seal(id, packed);
        call::is_handshake(&sealed).then_some(sealed)
    }

    /// Opens `nick`'s handshake for `id` and weighs its key against the one
    /// they presented before. A new key from somebody unverified is kept.
    pub(crate) fn unseal(&mut self, nick: &str, id: &str, handshake: &str) -> Unsealed {
        let Some(opened) = identity::open(id, handshake) else {
            return Unsealed::Broken;
        };
        let folded = self.fold(nick);
        let known = self.call_keys.get(&folded);
        let trust = identity::trust(known, &opened.key);
        if trust == CallTrust::KeyChanged {
            return Unsealed::Changed { key: opened.key };
        }
        if known.is_none_or(|known| known.key != opened.key) {
            let key = KnownKey {
                key: opened.key.clone(),
                verified: false,
            };
            self.call_keys.insert(folded, key);
            self.actions.push(Action::RememberCallKey {
                nick: nick.to_string(),
                key: opened.key.clone(),
            });
        }
        Unsealed::Open {
            packed: opened.packed,
            key: opened.key,
            trust,
        }
    }

    /// Whether a call can travel on this network at all: the tag needs
    /// `message-tags`, and a server may drop it by name.
    pub fn calls_available(&self) -> bool {
        self.registered
            && self.caps.is_enabled("message-tags")
            && !self.isupport.denies_client_tag(call::TAG)
    }

    /// Every call this session remembers.
    pub fn calls(&self) -> Vec<Call> {
        self.calls
            .iter()
            .map(|record| record.call.clone())
            .collect()
    }

    /// Rings somebody. A call already running is put on hold.
    pub fn start_call(&mut self, nick: &str, video: bool) -> (Result<Call, String>, Vec<Action>) {
        let rung = self.ring(nick, video);
        (rung, self.drain())
    }

    fn ring(&mut self, nick: &str, video: bool) -> Result<Call, String> {
        self.can_call(nick)?;
        self.hold_others(None);

        let id = Uuid::new_v4().simple().to_string();
        let peer = self.canonical_nick(nick);
        self.touch_query(&peer, None);
        self.send_signal(
            &peer,
            &Signal::Ring {
                id: id.clone(),
                version: call::VERSION,
                video,
            },
        );
        let call = Call {
            id,
            network: self.config.network.clone(),
            peer: peer.clone(),
            direction: CallDirection::Outgoing,
            media: media(video),
            state: CallState::Calling,
            ended: None,
            started: now(),
            answered: false,
            connected: None,
            muted: false,
            camera: video,
            peer_held: false,
            speaking: false,
            peer_speaking: false,
            trust: None,
            code: None,
        };
        self.calls.push(CallRecord {
            call: call.clone(),
            peer: self.fold(nick),
            deadline: Some(Instant::now() + RING_FOR),
            connected_at: None,
            prepared: false,
            connecting: false,
            camera_problem: None,
            peer_key: None,
        });
        self.emit_call(self.calls.len() - 1);
        Ok(call)
    }

    fn can_call(&self, nick: &str) -> Result<(), String> {
        if self.isupport.is_channel(nick) {
            return Err("A call is with one person, not with a channel".into());
        }
        if !self.registered {
            return Err(format!("Not connected to {}", self.network_name()));
        }
        if !self.calls_available() {
            return Err(format!(
                "{} does not pass on what a call needs, so calls cannot be made there",
                self.network_name()
            ));
        }
        if self.is_me(nick) {
            return Err("You cannot call yourself".into());
        }
        let peer = self.fold(nick);
        if self
            .calls
            .iter()
            .any(|record| record.live() && record.peer == peer)
        {
            return Err(format!("You are already in a call with {nick}"));
        }
        Ok(())
    }

    /// Answers an incoming call. A call already running is put on hold.
    pub fn accept_call(&mut self, id: &str, video: bool) -> (Result<(), String>, Vec<Action>) {
        let answered = self.answer(id, video);
        (answered, self.drain())
    }

    fn answer(&mut self, id: &str, video: bool) -> Result<(), String> {
        let Some(at) = self.call_at(id) else {
            return Err("That call is no longer there to answer".into());
        };
        if self.calls[at].call.state != CallState::Incoming {
            return Err("That call is no longer ringing".into());
        }
        self.hold_others(Some(at));
        let peer = self.calls[at].call.peer.clone();
        self.leave_room_for_call(&peer);

        let record = &mut self.calls[at];
        record.call.state = CallState::Connecting;
        record.call.answered = true;
        record.call.camera = video;
        // Answering a voice call with the camera makes it a video call: this
        // side makes the offer, so it decides what the call carries.
        if video {
            record.call.media = CallMedia::AudioVideo;
        }
        record.deadline = Some(Instant::now() + CONNECT_FOR);
        record.prepared = true;
        self.actions.push(Action::PrepareCall {
            id: id.to_string(),
            video: record.call.media == CallMedia::AudioVideo,
            camera: video,
            remote: None,
        });
        self.emit_call(at);
        Ok(())
    }

    pub fn decline_call(&mut self, id: &str) -> Vec<Action> {
        self.decline(id);
        self.drain()
    }

    fn decline(&mut self, id: &str) {
        if let Some(at) = self.call_at(id) {
            if self.calls[at].call.state == CallState::Incoming {
                let peer = self.calls[at].call.peer.clone();
                self.send_signal(&peer, &Signal::Decline { id: id.to_string() });
                self.end_call(at, CallEndReason::Declined, false);
            }
        }
    }

    /// Ends a call from this side, whatever state it is in.
    pub fn hang_up(&mut self, id: &str) -> Vec<Action> {
        self.end_here(id);
        self.drain()
    }

    fn end_here(&mut self, id: &str) {
        match self.call_at(id) {
            Some(at) if self.calls[at].call.state == CallState::Incoming => self.decline(id),
            Some(at) => self.end_call(at, CallEndReason::HungUp, true),
            None => {}
        }
    }

    /// Mutes this side's microphone in a call, or unmutes it.
    pub fn set_call_muted(&mut self, id: &str, muted: bool) -> Vec<Action> {
        if let Some(at) = self.call_at(id) {
            let record = &mut self.calls[at];
            if record.call.muted != muted {
                record.call.muted = muted;
                if record.prepared {
                    self.actions.push(Action::MuteCall {
                        id: id.to_string(),
                        muted,
                    });
                }
                self.emit_call(at);
            }
        }
        self.drain()
    }

    /// Turns this side's camera on or off. Only a video call has pictures to
    /// carry; a voice call stays one.
    pub fn set_call_camera(&mut self, id: &str, on: bool) -> Vec<Action> {
        if let Some(at) = self.call_at(id) {
            let record = &mut self.calls[at];
            let can = !on || record.call.media == CallMedia::AudioVideo;
            if record.live() && can && record.call.camera != on {
                record.call.camera = on;
                if record.prepared {
                    self.actions.push(Action::CameraCall {
                        id: id.to_string(),
                        on,
                    });
                }
                self.emit_call(at);
            }
        }
        self.drain()
    }

    /// The camera would not open: the call goes on without it, and the
    /// conversation says why.
    pub fn call_camera_failed(&mut self, id: &str, problem: &str) -> Vec<Action> {
        if let Some(at) = self.call_at(id) {
            self.calls[at].call.camera = false;
            if self.calls[at].camera_problem.as_deref() != Some(problem) {
                self.calls[at].camera_problem = Some(problem.to_string());
                self.note_in_call(at, problem);
            }
            self.emit_call(at);
        }
        self.drain()
    }

    /// Puts a connected call on hold, or takes it off. Taking one off holds
    /// whichever other call was running.
    pub fn hold_call(&mut self, id: &str, held: bool) -> Vec<Action> {
        let Some(at) = self.call_at(id) else {
            return self.drain();
        };
        let from = match held {
            true => CallState::Active,
            false => CallState::OnHold,
        };
        if self.calls[at].call.state != from {
            return self.drain();
        }
        if !held {
            self.hold_others(Some(at));
            let peer = self.calls[at].call.peer.clone();
            self.leave_room_for_call(&peer);
        }
        self.set_held(at, held);
        self.drain()
    }

    /// The media's handshake for this end, ready to send.
    pub fn call_handshake(&mut self, id: &str, handshake: &str) -> Vec<Action> {
        let Some(at) = self.call_at(id) else {
            return self.drain();
        };
        if self.calls[at].call.state != CallState::Connecting {
            return self.drain();
        }
        let Some(handshake) = call::is_handshake(handshake)
            .then(|| self.seal(id, handshake))
            .flatten()
        else {
            self.end_call(at, CallEndReason::Unreachable, true);
            return self.drain();
        };
        let id = id.to_string();
        let signal = match self.calls[at].call.direction {
            CallDirection::Incoming => Signal::Accept { id, handshake },
            CallDirection::Outgoing => Signal::Connect { id, handshake },
        };
        let peer = self.calls[at].call.peer.clone();
        self.send_signal(&peer, &signal);
        self.drain()
    }

    /// The media reached the other end. Whatever else was running goes on
    /// hold: it may have connected while this one was still ringing, and two
    /// people must never hear the microphone at once.
    pub fn call_connected(&mut self, id: &str) -> Vec<Action> {
        if let Some(at) = self.call_at(id) {
            if self.calls[at].call.state == CallState::Connecting {
                self.hold_others(Some(at));
                let peer = self.calls[at].call.peer.clone();
                self.leave_room_for_call(&peer);
                let record = &mut self.calls[at];
                record.call.state = CallState::Active;
                record.call.connected = Some(now());
                record.connected_at = Some(Instant::now());
                record.deadline = None;
                self.emit_call(at);
            }
        }
        self.drain()
    }

    /// The other side put a connected call on hold, or took it off. Its media
    /// says so, since a call goes on without IRC.
    pub fn call_peer_held(&mut self, id: &str, held: bool) -> Vec<Action> {
        if let Some(at) = self.call_at(id) {
            let record = &mut self.calls[at];
            if record.connected() && record.call.peer_held != held {
                record.call.peer_held = held;
                self.emit_call(at);
            }
        }
        self.drain()
    }

    /// Who is talking in a connected call, as its media hears it.
    pub fn call_speaking(&mut self, id: &str, own: bool, peer: bool) -> Vec<Action> {
        if let Some(at) = self.call_at(id) {
            let record = &mut self.calls[at];
            let before = (record.call.speaking, record.call.peer_speaking);
            if record.connected() && before != (own, peer) {
                record.call.speaking = own;
                record.call.peer_speaking = peer;
                self.emit_call(at);
            }
        }
        self.drain()
    }

    /// A call on another network started running, so every one here goes on
    /// hold.
    pub fn hold_calls(&mut self) -> Vec<Action> {
        self.hold_others(None);
        self.drain()
    }

    /// The other side closed the connection itself, which is a hang-up that
    /// may arrive before IRC's, or without it.
    pub fn call_closed(&mut self, id: &str) -> Vec<Action> {
        if let Some(at) = self.call_at(id) {
            self.end_call(at, CallEndReason::HungUp, false);
        }
        self.drain()
    }

    /// Something about a call the person in it should know, said in the
    /// conversation: a microphone that went away, say.
    pub fn call_note(&mut self, id: &str, text: &str) -> Vec<Action> {
        if let Some(at) = self.call_at(id) {
            self.note_in_call(at, text);
        }
        self.drain()
    }

    fn note_in_call(&mut self, at: usize, text: &str) {
        let target = self.canonical(&self.calls[at].call.peer);
        let note = self.local_message(&target, MessageKind::Client, text.to_string());
        self.append(note);
    }

    /// The media found no way to the other end, or lost it. `problem` is a
    /// sentence for the user when the trouble was on this side, such as a
    /// microphone that would not open.
    pub fn call_failed(&mut self, id: &str, problem: Option<String>) -> Vec<Action> {
        if let Some(at) = self.call_at(id) {
            let reason = match self.calls[at].connected_at {
                Some(_) => CallEndReason::Disconnected,
                None => CallEndReason::Unreachable,
            };
            self.end_call_noting(at, reason, true, problem);
        }
        self.drain()
    }

    /// Ends every call whose state has run out by `now`.
    pub fn expire_calls(&mut self, now: Instant) -> Vec<Action> {
        // By id: ending a call can drop an old one from the front, which
        // moves every other.
        let due: Vec<String> = self
            .calls
            .iter()
            .filter(|record| record.live() && record.deadline.is_some_and(|at| at <= now))
            .map(|record| record.call.id.clone())
            .collect();
        for id in due {
            let Some(at) = self.call_at(&id) else {
                continue;
            };
            match self.calls[at].call.state {
                CallState::Calling | CallState::Ringing => {
                    self.end_call(at, CallEndReason::NoAnswer, true)
                }
                // The caller gives up first, so this is a caller that went
                // quiet: there is nobody to tell.
                CallState::Incoming => self.end_call(at, CallEndReason::NoAnswer, false),
                _ => self.end_call(at, CallEndReason::Unreachable, true),
            }
        }
        self.expire_room(now);
        self.drain()
    }

    /// A call line from somebody, already past ignore.
    pub(crate) fn handle_call_signal(&mut self, message: &Message, sender: &Sender, value: &str) {
        // `echo-message` hands our own lines back, and a server that stores
        // them would replay a ring from last week.
        if self.in_history(message) {
            return;
        }
        let Some(signal) = call::parse(value) else {
            return;
        };
        if sender.is_self {
            self.settled_elsewhere(message.param(0).unwrap_or_default(), &signal);
            return;
        }
        if self.room_signal(message, sender, &signal) {
            return;
        }
        let peer = self.fold(&sender.nick);
        if let Signal::Ring { id, version, video } = signal {
            self.rung(sender, &peer, id, version, video);
            return;
        }
        let Some(at) = self.calls.iter().position(|record| {
            record.live() && record.call.id == signal.id() && record.peer == peer
        }) else {
            return;
        };
        let state = self.calls[at].call.state;
        let outgoing = self.calls[at].call.direction == CallDirection::Outgoing;
        match signal {
            Signal::Ringing { .. } if outgoing && state == CallState::Calling => {
                self.calls[at].call.state = CallState::Ringing;
                self.emit_call(at);
            }
            Signal::Accept { id, handshake }
                if outgoing && matches!(state, CallState::Calling | CallState::Ringing) =>
            {
                let Some((packed, key, trust)) = self.opened(at, &sender.nick, &id, &handshake)
                else {
                    return;
                };
                // Somebody can answer a voice call with their camera, which
                // makes it a video call at both ends.
                let pictures = ircx_media::offers_video(&packed);
                self.keyed(at, key, trust);
                let record = &mut self.calls[at];
                record.call.state = CallState::Connecting;
                record.call.answered = true;
                if pictures {
                    record.call.media = CallMedia::AudioVideo;
                }
                record.deadline = Some(Instant::now() + CONNECT_FOR);
                record.prepared = true;
                record.connecting = true;
                let video = record.call.media == CallMedia::AudioVideo;
                let camera = record.call.camera;
                self.actions.push(Action::PrepareCall {
                    id,
                    video,
                    camera,
                    remote: Some(packed),
                });
                self.emit_call(at);
            }
            Signal::Decline { .. }
                if outgoing && matches!(state, CallState::Calling | CallState::Ringing) =>
            {
                self.end_call(at, CallEndReason::Declined, false);
            }
            Signal::Connect { id, handshake }
                if !outgoing && state == CallState::Connecting && !self.calls[at].connecting =>
            {
                let Some((packed, key, trust)) = self.opened(at, &sender.nick, &id, &handshake)
                else {
                    return;
                };
                self.keyed(at, key, trust);
                self.calls[at].connecting = true;
                self.actions
                    .push(Action::ConnectCall { id, remote: packed });
                self.emit_call(at);
            }
            Signal::Hangup { .. } => self.end_call(at, CallEndReason::HungUp, false),
            _ => {}
        }
    }

    /// The SDP in a call's handshake, its key and what the key means. A
    /// changed key ends the call before anything is sent.
    fn opened(
        &mut self,
        at: usize,
        nick: &str,
        id: &str,
        handshake: &str,
    ) -> Option<(String, Vec<u8>, CallTrust)> {
        match self.unseal(nick, id, handshake) {
            Unsealed::Open { packed, key, trust } => Some((packed, key, trust)),
            Unsealed::Changed { key } => {
                self.keyed(at, key, CallTrust::KeyChanged);
                self.end_call(at, CallEndReason::KeyChanged, true);
                None
            }
            Unsealed::Broken => None,
        }
    }

    /// Records the other end's key on a call, and the code it makes.
    fn keyed(&mut self, at: usize, key: Vec<u8>, trust: CallTrust) {
        let code = self.code_with(&key);
        let record = &mut self.calls[at];
        record.call.trust = Some(trust);
        record.call.code = code;
        record.peer_key = Some(key);
    }

    /// The code this end and the holder of `key` read to each other.
    pub(crate) fn code_with(&self, key: &[u8]) -> Option<String> {
        let own = self.identity.as_ref()?.public();
        Some(identity::code(&own, key))
    }

    /// One of our own lines, from another client on this nick or echoed back.
    /// Another client that took a call ringing here, or turned it down, has
    /// settled it, so it stops ringing without a word. An echo finds nothing:
    /// a call this client answered is no longer ringing.
    fn settled_elsewhere(&mut self, target: &str, signal: &Signal) {
        let reason = match signal {
            Signal::Accept { .. } => CallEndReason::Elsewhere,
            Signal::Decline { .. } => CallEndReason::Declined,
            _ => return,
        };
        let peer = self.fold(target);
        if let Some(at) = self.call_at(signal.id()) {
            let record = &self.calls[at];
            if record.call.state == CallState::Incoming && record.peer == peer {
                self.end_quietly(at, reason);
            }
        }
    }

    fn rung(&mut self, sender: &Sender, peer: &str, id: String, version: u32, video: bool) {
        if version != call::VERSION || self.calls.iter().any(|record| record.call.id == id) {
            return;
        }
        if let Some(at) = self
            .calls
            .iter()
            .position(|record| record.live() && record.peer == peer)
        {
            // Both rang at once. Each side keeps the call whose id sorts
            // first, so both keep the same one without a word about it.
            let ours = &self.calls[at];
            let glare = ours.call.direction == CallDirection::Outgoing
                && matches!(ours.call.state, CallState::Calling | CallState::Ringing);
            if !glare || ours.call.id < id {
                return;
            }
            self.end_quietly(at, CallEndReason::HungUp);
        }

        self.touch_query(&sender.nick, sender.account.clone());
        self.send_signal(&sender.nick, &Signal::Ringing { id: id.clone() });
        self.calls.push(CallRecord {
            call: Call {
                id,
                network: self.config.network.clone(),
                peer: sender.nick.clone(),
                direction: CallDirection::Incoming,
                media: media(video),
                state: CallState::Incoming,
                ended: None,
                started: now(),
                answered: false,
                connected: None,
                muted: false,
                camera: false,
                peer_held: false,
                speaking: false,
                peer_speaking: false,
                trust: None,
                code: None,
            },
            peer: peer.to_string(),
            deadline: Some(Instant::now() + OFFER_FOR),
            connected_at: None,
            prepared: false,
            connecting: false,
            camera_problem: None,
            peer_key: None,
        });
        self.emit_call(self.calls.len() - 1);
    }

    /// Somebody left the network. A call they had answered runs on its own
    /// connection, so only one still being arranged over IRC ends.
    pub(crate) fn calls_peer_left(&mut self, nick: &str) {
        let peer = self.fold(nick);
        for at in (0..self.calls.len()).rev() {
            let record = &self.calls[at];
            if record.live() && !record.connected() && record.peer == peer {
                self.end_call(at, CallEndReason::PeerLeft, false);
            }
        }
    }

    /// Somebody was ignored while calling: it stops ringing, and like the rest
    /// of what they send it gets no answer.
    pub(crate) fn calls_ignored(&mut self) {
        let ringing: Vec<String> = self
            .calls
            .iter()
            .filter(|record| record.call.state == CallState::Incoming)
            .filter(|record| self.is_ignored(&record.call.peer))
            .map(|record| record.call.id.clone())
            .collect();
        for id in ringing {
            if let Some(at) = self.call_at(&id) {
                self.end_quietly(at, CallEndReason::Declined);
            }
        }
    }

    pub(crate) fn calls_peer_renamed(&mut self, old: &str, new: &str) {
        self.room_peer_renamed(old, new);
        let old = self.fold(old);
        let folded = self.fold(new);
        let mut moved = Vec::new();
        for (at, record) in self.calls.iter_mut().enumerate() {
            if record.live() && record.peer == old {
                record.peer = folded.clone();
                record.call.peer = new.to_string();
                moved.push(at);
            }
        }
        for at in moved {
            self.emit_call(at);
        }
    }

    /// This end lost the network. Calls still being arranged over it end;
    /// connected ones run on their own connection.
    pub(crate) fn calls_disconnected(&mut self) {
        for at in (0..self.calls.len()).rev() {
            let record = &self.calls[at];
            if record.live() && !record.connected() {
                self.end_call(at, CallEndReason::Disconnected, false);
            }
        }
    }

    /// Hangs up every call, for a session that is stopping for good: the
    /// media ends with it, so none can outlive it.
    pub(crate) fn hang_up_all(&mut self) {
        let live: Vec<String> = self
            .calls
            .iter()
            .filter(|record| record.live())
            .map(|record| record.call.id.clone())
            .collect();
        for id in live {
            match self.call_at(&id) {
                // Not a decline: another client may still be ringing.
                Some(at) if self.calls[at].call.state == CallState::Incoming => {
                    self.end_call(at, CallEndReason::Disconnected, false);
                }
                Some(at) => self.end_call(at, CallEndReason::HungUp, true),
                None => {}
            }
        }
    }

    /// The same, for the task to say once the session has stopped.
    pub fn end_calls(&mut self) -> Vec<Action> {
        self.hang_up_all();
        self.leave_room(None);
        self.drain()
    }

    /// `/call [nick] [video]`: rings the nick, or the person this query is
    /// with.
    pub(crate) fn cmd_call(&mut self, target: &str, args: &str) -> CommandOutcome {
        let mut words = args.split_whitespace();
        let (nick, video) = match (words.next(), words.next(), words.next()) {
            (None, _, _) => (target, false),
            (Some("video"), None, _) => (target, true),
            (Some(nick), None, _) => (nick, false),
            (Some(nick), Some("video"), None) => (nick, true),
            _ => return CommandOutcome::Rejected("/call [nick] [video]".into()),
        };
        match self.ring(nick, video) {
            Ok(_) => CommandOutcome::Handled,
            Err(why) => CommandOutcome::Rejected(why),
        }
    }

    /// `/answer [video]`: answers the call ringing in this query, or the only
    /// one ringing.
    pub(crate) fn cmd_answer(&mut self, target: &str, args: &str) -> CommandOutcome {
        let video = match args {
            "" => false,
            "video" => true,
            _ => return CommandOutcome::Rejected("/answer [video]".into()),
        };
        let Some(id) = self.call_here(target, |state| state == CallState::Incoming) else {
            return CommandOutcome::Rejected("No call is ringing".into());
        };
        match self.answer(&id, video) {
            Ok(()) => CommandOutcome::Handled,
            Err(why) => CommandOutcome::Rejected(why),
        }
    }

    /// `/hangup`: ends the call in this query, or the only call there is.
    pub(crate) fn cmd_hangup(&mut self, target: &str) -> CommandOutcome {
        let Some(id) = self.call_here(target, |_| true) else {
            return CommandOutcome::Rejected("There is no call to hang up".into());
        };
        self.end_here(&id);
        CommandOutcome::Handled
    }

    /// The live call with whoever `target` is, or else the only live call in
    /// a state `wanted` takes.
    fn call_here(&self, target: &str, wanted: impl Fn(CallState) -> bool) -> Option<String> {
        let peer = self.fold(target);
        let live = || {
            self.calls
                .iter()
                .filter(|record| record.live() && wanted(record.call.state))
        };
        if let Some(record) = live().find(|record| record.peer == peer) {
            return Some(record.call.id.clone());
        }
        let mut all = live();
        match (all.next(), all.next()) {
            (Some(only), None) => Some(only.call.id.clone()),
            _ => None,
        }
    }

    fn call_at(&self, id: &str) -> Option<usize> {
        self.calls
            .iter()
            .position(|record| record.live() && record.call.id == id)
    }

    /// Puts every running call but `except` on hold.
    pub(crate) fn hold_others(&mut self, except: Option<usize>) {
        let running: Vec<usize> = self
            .calls
            .iter()
            .enumerate()
            .filter(|(at, record)| Some(*at) != except && record.call.state == CallState::Active)
            .map(|(at, _)| at)
            .collect();
        for at in running {
            self.set_held(at, true);
        }
    }

    fn set_held(&mut self, at: usize, held: bool) {
        self.calls[at].call.state = match held {
            true => CallState::OnHold,
            false => CallState::Active,
        };
        self.actions.push(Action::HoldCall {
            id: self.calls[at].call.id.clone(),
            held,
        });
        self.emit_call(at);
    }

    /// Ends a call nobody answered here, with no line about it on the wire or
    /// in the conversation.
    fn end_quietly(&mut self, at: usize, reason: CallEndReason) {
        let record = &mut self.calls[at];
        record.call.state = CallState::Ended;
        record.call.ended = Some(reason);
        (record.call.speaking, record.call.peer_speaking) = (false, false);
        record.deadline = None;
        self.emit_call(at);
        self.forget_old_calls();
    }

    fn end_call(&mut self, at: usize, reason: CallEndReason, tell_peer: bool) {
        self.end_call_noting(at, reason, tell_peer, None);
    }

    fn end_call_noting(
        &mut self,
        at: usize,
        reason: CallEndReason,
        tell_peer: bool,
        problem: Option<String>,
    ) {
        let record = &mut self.calls[at];
        record.call.state = CallState::Ended;
        record.call.ended = Some(reason);
        (record.call.speaking, record.call.peer_speaking) = (false, false);
        record.deadline = None;
        let id = record.call.id.clone();
        let peer = record.call.peer.clone();
        let lasted = record.connected_at.map(|at| at.elapsed());
        let direction = record.call.direction;
        let answered = record.call.answered;
        if record.prepared {
            self.actions.push(Action::EndCall { id: id.clone() });
        }
        if tell_peer {
            self.send_signal(&peer, &Signal::Hangup { id });
        }

        let target = self.canonical(&peer);
        let text = match problem {
            Some(problem) => format!("The call with {peer} ended: {problem}"),
            None => ended_line(&peer, direction, answered, reason, lasted),
        };
        let note = self.local_message(&target, MessageKind::Client, text);
        self.append(note);
        self.emit_call(at);
        self.forget_old_calls();
    }

    fn forget_old_calls(&mut self) {
        let ended = self.calls.iter().filter(|record| !record.live()).count();
        let mut extra = ended.saturating_sub(REMEMBERED);
        self.calls.retain(|record| {
            if extra > 0 && !record.live() {
                extra -= 1;
                return false;
            }
            true
        });
    }

    fn send_signal(&mut self, nick: &str, signal: &Signal) {
        if let Ok(line) = MessageBuilder::new("TAGMSG")
            .tag(call::TAG, Some(signal.to_value()))
            .param(nick)
            .build()
        {
            self.send_line(line.to_line());
        }
    }

    fn emit_call(&mut self, at: usize) {
        let call = Box::new(self.calls[at].call.clone());
        self.emit(IrcxEvent::CallUpdated { call });
    }

    fn in_history(&self, message: &Message) -> bool {
        message
            .tag("batch")
            .and_then(|reference| self.batches.get(reference))
            .is_some_and(|batch| batch.source != MessageSource::Live)
    }
}

fn media(video: bool) -> CallMedia {
    match video {
        true => CallMedia::AudioVideo,
        false => CallMedia::Audio,
    }
}

/// The line a call leaves in the conversation once it is over.
fn ended_line(
    peer: &str,
    direction: CallDirection,
    answered: bool,
    reason: CallEndReason,
    lasted: Option<Duration>,
) -> String {
    if let Some(lasted) = lasted {
        return format!("Call with {peer} · {}", clock(lasted));
    }
    let incoming = direction == CallDirection::Incoming;
    match reason {
        CallEndReason::Unreachable => format!(
            "Couldn't reach {peer} directly. A STUN or TURN server in Settings → Calls can help."
        ),
        CallEndReason::Disconnected => {
            format!("The call with {peer} ended when the connection dropped")
        }
        CallEndReason::PeerLeft => format!("{peer} left before the call connected"),
        CallEndReason::Declined if incoming => format!("Declined a call from {peer}"),
        CallEndReason::Declined => format!("{peer} declined the call"),
        CallEndReason::Elsewhere => format!("The call from {peer} was taken on another client"),
        CallEndReason::HungUp if incoming && answered => {
            format!("Call with {peer} ended before it connected")
        }
        CallEndReason::NoAnswer | CallEndReason::HungUp if incoming => {
            format!("Missed call from {peer}")
        }
        CallEndReason::NoAnswer => format!("{peer} didn't answer"),
        CallEndReason::HungUp => format!("Call to {peer} ended before it connected"),
        CallEndReason::KeyChanged => format!(
            "{peer}'s call key is not the one you verified, so the call was refused. \
             Somebody may be in the middle, or {peer} may be on a new computer."
        ),
    }
}

/// `4:12`, or `1:04:12` past the hour.
fn clock(lasted: Duration) -> String {
    let seconds = lasted.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match hours {
        0 => format!("{minutes}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use ircx_ipc::{CallEndReason, CallState, IrcxEvent};

    use super::*;
    use crate::session::SessionConfig;

    pub(crate) const HANDSHAKE: &str = "eyJ1ZnJhZyI6ImFiY2QifQ==";

    pub(crate) fn session() -> SessionState {
        let mut session = SessionState::new(SessionConfig {
            network: "ergo".into(),
            name: "ergo".into(),
            host: "127.0.0.1".into(),
            port: 6667,
            tls: false,
            tls_verify: true,
            socks5_proxy: None,
            client_certificate: None,
            nick: "me".into(),
            alt_nicks: Vec::new(),
            username: "me".into(),
            realname: "me".into(),
            sasl: None,
            connect_commands: Vec::new(),
            autojoin: Vec::new(),
            quit_message: None,
            part_message: None,
            away_message: None,
        });
        session.registered = true;
        session.caps.record_available("message-tags batch");
        session.caps.ack("message-tags batch");
        session.set_call_identity(Arc::new(identity_of("me")), Vec::new());
        session
    }

    /// The identity `nick`'s client signs with in these tests.
    pub(crate) fn identity_of(nick: &str) -> Identity {
        let mut seed = [0x5a; 32];
        for (at, byte) in nick.to_lowercase().bytes().enumerate() {
            seed[at % 32] ^= byte;
        }
        Identity::from_seed(&seed).unwrap()
    }

    /// `HANDSHAKE` for `id`, sealed by this end.
    pub(crate) fn sealed(id: &str) -> String {
        identity_of("me").seal(id, HANDSHAKE)
    }

    /// A call line from `nick`, as the server relays it. A `HANDSHAKE` in it
    /// is sealed by `nick`, as their client would.
    pub(crate) fn from(nick: &str, value: &str) -> String {
        let words: Vec<&str> = value.split(' ').collect();
        let value = match words.as_slice() {
            [op @ ("accept" | "connect" | "meet"), id, HANDSHAKE] => {
                format!("{op} {id} {}", identity_of(nick).seal(id, HANDSHAKE))
            }
            _ => value.to_string(),
        };
        format!(
            "@{}={} :{nick}!u@host TAGMSG me",
            call::TAG,
            value.replace(' ', "\\s")
        )
    }

    /// The call signals among `actions`, in order.
    fn signals(actions: &[Action]) -> Vec<Signal> {
        actions
            .iter()
            .filter_map(|action| match action {
                Action::Send { line, .. } => Message::parse(line).ok(),
                _ => None,
            })
            .filter_map(|message| message.tag(call::TAG).and_then(call::parse))
            .collect()
    }

    /// The lines a call left in the conversation.
    fn notes(actions: &[Action]) -> Vec<String> {
        actions
            .iter()
            .filter_map(|action| match action {
                Action::Emit(event) => match event.as_ref() {
                    IrcxEvent::MessagesAppended { messages, .. } => Some(messages.clone()),
                    _ => None,
                },
                _ => None,
            })
            .flatten()
            .map(|message| message.text)
            .collect()
    }

    fn only(session: &SessionState) -> Call {
        let calls = session.calls();
        assert_eq!(calls.len(), 1, "{calls:?}");
        calls[0].clone()
    }

    fn ring(session: &mut SessionState, nick: &str, id: &str) -> Vec<Action> {
        session.on_line(&from(nick, &format!("ring {id} 2 audio")))
    }

    #[test]
    fn a_call_out_goes_from_ring_to_connected_to_over() {
        let mut session = session();
        let (call, actions) = session.start_call("sable", false);
        let call = call.unwrap();
        assert_eq!(call.state, CallState::Calling);
        assert_eq!(
            signals(&actions),
            [Signal::Ring {
                id: call.id.clone(),
                version: call::VERSION,
                video: false
            }]
        );

        session.on_line(&from("sable", &format!("ringing {}", call.id)));
        assert_eq!(only(&session).state, CallState::Ringing);

        let actions = session.on_line(&from("sable", &format!("accept {} {HANDSHAKE}", call.id)));
        assert_eq!(only(&session).state, CallState::Connecting);
        assert!(actions.iter().any(|action| matches!(
            action,
            Action::PrepareCall { id, video: false, remote: Some(remote), .. }
                if *id == call.id && remote == HANDSHAKE
        )));

        let actions = session.call_handshake(&call.id, "b3Vycw==");
        assert_eq!(
            signals(&actions),
            [Signal::Connect {
                id: call.id.clone(),
                handshake: identity_of("me").seal(&call.id, "b3Vycw==")
            }]
        );

        session.call_connected(&call.id);
        let active = only(&session);
        assert_eq!(active.state, CallState::Active);
        assert!(active.connected.is_some());

        let actions = session.hang_up(&call.id);
        assert_eq!(
            signals(&actions),
            [Signal::Hangup {
                id: call.id.clone()
            }]
        );
        assert!(actions
            .iter()
            .any(|action| matches!(action, Action::EndCall { id } if *id == call.id)));
        assert_eq!(notes(&actions), ["Call with sable · 0:00"]);
        assert_eq!(only(&session).ended, Some(CallEndReason::HungUp));
    }

    #[test]
    fn a_call_in_is_answered_and_connected() {
        let mut session = session();
        let actions = ring(&mut session, "sable", "abc");
        assert_eq!(signals(&actions), [Signal::Ringing { id: "abc".into() }]);
        let incoming = only(&session);
        assert_eq!(incoming.state, CallState::Incoming);
        assert_eq!(incoming.direction, CallDirection::Incoming);
        assert_eq!(incoming.peer, "sable");

        let (accepted, actions) = session.accept_call("abc", true);
        accepted.unwrap();
        assert!(actions.iter().any(|action| matches!(
            action,
            Action::PrepareCall { id, video: true, camera: true, remote: None } if id == "abc"
        )));
        // Nothing with an address in it goes out until the media has one.
        assert!(signals(&actions).is_empty());

        let actions = session.call_handshake("abc", HANDSHAKE);
        assert_eq!(
            signals(&actions),
            [Signal::Accept {
                id: "abc".into(),
                handshake: sealed("abc")
            }]
        );

        let actions = session.on_line(&from("sable", &format!("connect abc {HANDSHAKE}")));
        assert!(actions.iter().any(|action| matches!(
            action,
            Action::ConnectCall { id, remote } if id == "abc" && remote == HANDSHAKE
        )));
        // Said twice, it is handed on once.
        let again = session.on_line(&from("sable", &format!("connect abc {HANDSHAKE}")));
        assert!(!again
            .iter()
            .any(|action| matches!(action, Action::ConnectCall { .. })));

        session.call_connected("abc");
        assert_eq!(only(&session).state, CallState::Active);

        let actions = session.on_line(&from("sable", "hangup abc"));
        assert!(signals(&actions).is_empty());
        assert_eq!(only(&session).ended, Some(CallEndReason::HungUp));
    }

    #[test]
    fn nobody_answering_ends_both_sides_with_a_line() {
        let mut session = session();
        let (call, _) = session.start_call("sable", false);
        let id = call.unwrap().id;
        let later = Instant::now() + RING_FOR + Duration::from_secs(1);
        let actions = session.expire_calls(later);
        assert_eq!(signals(&actions), [Signal::Hangup { id }]);
        assert_eq!(notes(&actions), ["sable didn't answer"]);
        assert_eq!(only(&session).ended, Some(CallEndReason::NoAnswer));

        let mut session = self::session();
        ring(&mut session, "sable", "abc");
        let actions = session.expire_calls(Instant::now() + OFFER_FOR + Duration::from_secs(1));
        assert!(signals(&actions).is_empty());
        assert_eq!(notes(&actions), ["Missed call from sable"]);
    }

    #[test]
    fn an_answer_that_never_connects_is_unreachable() {
        let mut session = session();
        ring(&mut session, "sable", "abc");
        session.accept_call("abc", false).0.unwrap();
        let actions = session.expire_calls(Instant::now() + CONNECT_FOR + Duration::from_secs(1));
        assert_eq!(signals(&actions), [Signal::Hangup { id: "abc".into() }]);
        assert!(actions
            .iter()
            .any(|action| matches!(action, Action::EndCall { .. })));
        assert_eq!(only(&session).ended, Some(CallEndReason::Unreachable));
        assert!(notes(&actions)[0].starts_with("Couldn't reach sable directly"));
    }

    #[test]
    fn declining_tells_the_caller() {
        let mut session = session();
        ring(&mut session, "sable", "abc");
        let actions = session.decline_call("abc");
        assert_eq!(signals(&actions), [Signal::Decline { id: "abc".into() }]);
        assert_eq!(notes(&actions), ["Declined a call from sable"]);

        let mut session = self::session();
        let id = session.start_call("sable", false).0.unwrap().id;
        let actions = session.on_line(&from("sable", &format!("decline {id}")));
        assert_eq!(notes(&actions), ["sable declined the call"]);
        assert_eq!(only(&session).ended, Some(CallEndReason::Declined));
    }

    #[test]
    fn an_ignored_nick_cannot_ring() {
        let mut session = session();
        session.set_ignored(vec!["sable".into()]);
        let actions = ring(&mut session, "sable", "abc");
        assert!(signals(&actions).is_empty());
        assert!(session.calls().is_empty());
    }

    #[test]
    fn a_ring_from_history_is_not_a_ring() {
        let mut session = session();
        session.on_line(":ergo.test BATCH +h1 chathistory sable");
        let line = format!("@batch=h1;{}", &from("sable", "ring abc 2 audio")[1..]);
        let actions = session.on_line(&line);
        session.on_line(":ergo.test BATCH -h1");
        assert!(signals(&actions).is_empty());
        assert!(session.calls().is_empty());
    }

    #[test]
    fn drops_what_is_not_this_persons_call() {
        let mut session = session();
        ring(&mut session, "sable", "abc");
        // Somebody else cannot hang up sable's call.
        session.on_line(&from("cinder", "hangup abc"));
        assert_eq!(only(&session).state, CallState::Incoming);
        // A call line to a channel is nobody's call.
        session.on_line(&format!(
            "@{}=ring\\sxyz\\s1\\saudio :cinder!u@host TAGMSG #ircx",
            call::TAG
        ));
        // A version this one does not speak goes unanswered.
        let actions = session.on_line(&from("cinder", "ring v1 1 audio"));
        assert!(signals(&actions).is_empty());
        assert_eq!(session.calls().len(), 1);
        // A second ring from somebody already ringing is dropped.
        let actions = ring(&mut session, "sable", "again");
        assert!(signals(&actions).is_empty());
        assert_eq!(session.calls().len(), 1);
    }

    #[test]
    fn when_both_ring_at_once_both_keep_the_same_call() {
        let mut session = session();
        let ours = session.start_call("sable", false).0.unwrap().id;
        // Their id sorts after ours: ours stands, theirs is dropped.
        let later = format!("{ours}z");
        let actions = session.on_line(&from("sable", &format!("ring {later} 2 audio")));
        assert!(signals(&actions).is_empty());
        assert_eq!(only(&session).id, ours);

        let mut session = self::session();
        session.start_call("sable", false).0.unwrap();
        // Theirs sorts first: ours gives way and theirs rings here.
        let actions = ring(&mut session, "sable", "0");
        assert_eq!(signals(&actions), [Signal::Ringing { id: "0".into() }]);
        let live: Vec<Call> = session
            .calls()
            .into_iter()
            .filter(|call| call.state != CallState::Ended)
            .collect();
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].id, "0");
    }

    #[test]
    fn answering_puts_the_running_call_on_hold() {
        let mut session = session();
        ring(&mut session, "sable", "first");
        session.accept_call("first", false).0.unwrap();
        session.call_connected("first");

        ring(&mut session, "cinder", "second");
        let (accepted, actions) = session.accept_call("second", false);
        accepted.unwrap();
        assert!(actions.iter().any(|action| matches!(
            action,
            Action::HoldCall { id, held: true } if id == "first"
        )));
        session.call_connected("second");

        // Taking the first off hold holds the second.
        let actions = session.hold_call("first", false);
        assert!(actions.iter().any(|action| matches!(
            action,
            Action::HoldCall { id, held: true } if id == "second"
        )));
        let states: Vec<(String, CallState)> = session
            .calls()
            .into_iter()
            .map(|call| (call.id, call.state))
            .collect();
        assert_eq!(
            states,
            [
                ("first".to_string(), CallState::Active),
                ("second".to_string(), CallState::OnHold)
            ]
        );
    }

    #[test]
    fn a_server_that_will_not_carry_the_tag_gets_no_calls() {
        let mut session = session();
        session
            .isupport
            .apply(&["CLIENTTAGDENY=*,-typing".to_string()]);
        assert!(!session.calls_available());
        let (started, actions) = session.start_call("sable", false);
        assert!(started.is_err());
        assert!(signals(&actions).is_empty());

        let mut session = self::session();
        session.caps.forget_all();
        assert!(!session.calls_available());
        assert!(session.start_call("sable", false).0.is_err());
        assert!(session.start_call("#ircx", false).0.is_err());
    }

    #[test]
    fn leaving_ends_a_ring_but_not_a_connected_call() {
        let mut session = session();
        ring(&mut session, "sable", "abc");
        let actions = session.on_line(":sable!u@host QUIT :bye");
        assert_eq!(notes(&actions), ["sable left before the call connected"]);
        assert_eq!(only(&session).ended, Some(CallEndReason::PeerLeft));

        let mut session = self::session();
        ring(&mut session, "sable", "abc");
        session.accept_call("abc", false).0.unwrap();
        session.call_connected("abc");
        session.on_line(":sable!u@host QUIT :bye");
        assert_eq!(only(&session).state, CallState::Active);
        session.on_disconnected("the connection ended");
        assert_eq!(only(&session).state, CallState::Active);
    }

    #[test]
    fn a_rename_follows_the_call() {
        let mut session = session();
        ring(&mut session, "sable", "abc");
        session.on_line(":sable!u@host NICK sable_");
        assert_eq!(only(&session).peer, "sable_");
        session.on_line(&from("sable_", "hangup abc"));
        assert_eq!(only(&session).ended, Some(CallEndReason::HungUp));
    }

    #[test]
    fn the_composer_rings_answers_and_hangs_up() {
        let mut session = session();
        assert!(matches!(
            session.dispatch("sable", "/call", None),
            CommandOutcome::Handled
        ));
        let call = only(&session);
        assert_eq!(
            (call.peer.as_str(), call.media),
            ("sable", CallMedia::Audio)
        );
        assert!(matches!(
            session.dispatch("sable", "/hangup", None),
            CommandOutcome::Handled
        ));
        assert_eq!(only(&session).ended, Some(CallEndReason::HungUp));

        let mut session = self::session();
        session.dispatch("#ircx", "/call cinder video", None);
        assert_eq!(only(&session).media, CallMedia::AudioVideo);
        assert!(matches!(
            session.dispatch("#ircx", "/call", None),
            CommandOutcome::Rejected(_)
        ));

        let mut session = self::session();
        assert!(matches!(
            session.dispatch("#ircx", "/answer", None),
            CommandOutcome::Rejected(_)
        ));
        ring(&mut session, "sable", "abc");
        // From anywhere, when only one call is ringing.
        assert!(matches!(
            session.dispatch("#ircx", "/answer", None),
            CommandOutcome::Handled
        ));
        assert_eq!(only(&session).state, CallState::Connecting);
    }

    #[test]
    fn muting_reaches_the_media_once_there_is_some() {
        let mut session = session();
        ring(&mut session, "sable", "abc");
        // Not answered yet: nothing to mute but the record.
        let actions = session.set_call_muted("abc", true);
        assert!(!actions
            .iter()
            .any(|action| matches!(action, Action::MuteCall { .. })));
        assert!(only(&session).muted);
        session.accept_call("abc", false).0.unwrap();
        let actions = session.set_call_muted("abc", false);
        assert!(actions.iter().any(|action| matches!(
            action,
            Action::MuteCall { id, muted: false } if id == "abc"
        )));
    }

    #[test]
    fn talking_is_said_once_and_ends_with_the_call() {
        let mut session = session();
        ring(&mut session, "sable", "abc");
        // Nobody talks in a call that is only ringing.
        assert!(session.call_speaking("abc", true, true).is_empty());
        session.accept_call("abc", false).0.unwrap();
        session.call_connected("abc");
        assert_eq!(session.call_speaking("abc", true, false).len(), 1);
        assert!(session.call_speaking("abc", true, false).is_empty());
        assert!(only(&session).speaking && !only(&session).peer_speaking);
        session.hang_up("abc");
        assert!(!only(&session).speaking);
    }

    #[test]
    fn a_device_that_will_not_open_says_so() {
        let mut session = session();
        ring(&mut session, "sable", "abc");
        session.accept_call("abc", false).0.unwrap();
        let actions = session.call_failed("abc", Some("No microphone was found".into()));
        assert_eq!(
            notes(&actions),
            ["The call with sable ended: No microphone was found"]
        );
        assert_eq!(signals(&actions), [Signal::Hangup { id: "abc".into() }]);
    }

    #[test]
    fn the_camera_comes_and_goes_in_a_video_call_only() {
        let mut voice = session();
        ring(&mut voice, "sable", "voice");
        voice.accept_call("voice", false).0.unwrap();
        let actions = voice.set_call_camera("voice", true);
        assert!(!actions
            .iter()
            .any(|action| matches!(action, Action::CameraCall { .. })));
        assert!(!only(&voice).camera, "a voice call stays one");

        let mut session = session();
        ring(&mut session, "sable", "abc");
        // Answering with the camera makes the call carry pictures.
        let (accepted, actions) = session.accept_call("abc", true);
        accepted.unwrap();
        assert!(actions.iter().any(|action| matches!(
            action,
            Action::PrepareCall {
                video: true,
                camera: true,
                ..
            }
        )));
        assert_eq!(only(&session).media, CallMedia::AudioVideo);
        let actions = session.set_call_camera("abc", false);
        assert!(actions.iter().any(|action| matches!(
            action,
            Action::CameraCall { id, on: false } if id == "abc"
        )));
        assert!(!only(&session).camera);
        session.set_call_camera("abc", true);
        assert!(only(&session).camera);
    }

    #[test]
    fn a_camera_that_will_not_open_leaves_the_call_going() {
        let mut session = session();
        ring(&mut session, "sable", "abc");
        session.accept_call("abc", true).0.unwrap();
        let actions = session.call_camera_failed("abc", "The camera could not be opened: busy");
        assert_eq!(notes(&actions), ["The camera could not be opened: busy"]);
        assert!(signals(&actions).is_empty(), "no hang-up");
        let call = only(&session);
        assert!(!call.camera);
        assert_eq!(call.state, CallState::Connecting);
    }

    #[test]
    fn the_same_camera_problem_is_said_once_per_call() {
        let mut session = session();
        ring(&mut session, "sable", "abc");
        session.accept_call("abc", true).0.unwrap();
        session.call_camera_failed("abc", "No camera was found");
        let again = session.call_camera_failed("abc", "No camera was found");
        assert!(notes(&again).is_empty());
        let other = session.call_camera_failed("abc", "Your camera stopped");
        assert_eq!(notes(&other), ["Your camera stopped"]);
    }

    #[test]
    fn connecting_holds_whatever_connected_meanwhile() {
        let mut session = session();
        let id = session.start_call("sable", false).0.unwrap().id;
        ring(&mut session, "kestrel", "abc");
        session.accept_call("abc", false).0.unwrap();
        session.call_connected("abc");
        // Sable picks up only now.
        session.on_line(&from("sable", &format!("accept {id} {HANDSHAKE}")));
        let actions = session.call_connected(&id);
        assert!(actions.iter().any(|action| matches!(
            action,
            Action::HoldCall { id, held: true } if id == "abc"
        )));
        let running = |session: &SessionState| {
            session
                .calls()
                .into_iter()
                .filter(|call| call.state == CallState::Active)
                .map(|call| call.peer)
                .collect::<Vec<_>>()
        };
        assert_eq!(running(&session), ["sable"]);

        // A call on another network holds this one too.
        session.hold_calls();
        assert!(running(&session).is_empty());
    }

    #[test]
    fn stopping_for_good_ends_a_connected_call() {
        let mut session = session();
        ring(&mut session, "sable", "abc");
        session.accept_call("abc", false).0.unwrap();
        session.call_connected("abc");
        let actions = session.quit(None);
        assert_eq!(signals(&actions), [Signal::Hangup { id: "abc".into() }]);
        assert!(actions
            .iter()
            .any(|action| matches!(action, Action::EndCall { .. })));
        assert_eq!(only(&session).state, CallState::Ended);
        assert!(session.end_calls().is_empty(), "nothing left to end");

        // One still ringing is not turned down on another client's behalf.
        let mut session = self::session();
        ring(&mut session, "sable", "abc");
        assert!(signals(&session.end_calls()).is_empty());
        assert_eq!(only(&session).state, CallState::Ended);
    }

    #[test]
    fn a_call_taken_on_another_client_stops_ringing_here() {
        let mine = |value: &str| {
            format!(
                "@{}={} :me!u@host TAGMSG sable",
                call::TAG,
                value.replace(' ', "\\s")
            )
        };
        let mut session = session();
        ring(&mut session, "sable", "abc");
        let actions = session.on_line(&mine(&format!("accept abc {HANDSHAKE}")));
        assert!(signals(&actions).is_empty());
        assert!(notes(&actions).is_empty());
        assert_eq!(only(&session).ended, Some(CallEndReason::Elsewhere));
        assert!(session.accept_call("abc", false).0.is_err());

        let mut session = self::session();
        ring(&mut session, "sable", "abc");
        session.on_line(&mine("decline abc"));
        assert_eq!(only(&session).ended, Some(CallEndReason::Declined));

        // This client's own answer, echoed, changes nothing.
        let mut session = self::session();
        ring(&mut session, "sable", "abc");
        session.accept_call("abc", false).0.unwrap();
        session.on_line(&mine(&format!("accept abc {HANDSHAKE}")));
        assert_eq!(only(&session).state, CallState::Connecting);
    }

    #[test]
    fn an_answered_call_is_never_a_missed_one() {
        let mut session = session();
        ring(&mut session, "sable", "abc");
        assert!(!only(&session).answered);
        session.accept_call("abc", false).0.unwrap();
        let actions = session.hang_up("abc");
        assert_eq!(
            notes(&actions),
            ["Call with sable ended before it connected"]
        );
        assert!(only(&session).answered);
    }

    #[test]
    fn the_other_side_closing_the_connection_ends_the_call() {
        let mut session = session();
        ring(&mut session, "sable", "abc");
        session.accept_call("abc", false).0.unwrap();
        session.call_connected("abc");
        let actions = session.call_closed("abc");
        assert!(signals(&actions).is_empty());
        assert_eq!(only(&session).ended, Some(CallEndReason::HungUp));
    }

    #[test]
    fn running_out_ends_only_what_ran_out() {
        let mut session = session();
        for n in 0..REMEMBERED {
            let id = format!("old{n}");
            ring(&mut session, "sable", &id);
            session.decline_call(&id);
        }
        ring(&mut session, "cinder", "first");
        ring(&mut session, "kestrel", "running");
        session.accept_call("running", false).0.unwrap();
        session.call_connected("running");
        ring(&mut session, "wren", "last");
        session.expire_calls(Instant::now() + OFFER_FOR + Duration::from_secs(1));
        let state = |id: &str| {
            session
                .calls()
                .into_iter()
                .find(|call| call.id == id)
                .map(|call| call.state)
        };
        assert_eq!(state("running"), Some(CallState::Active));
        assert_eq!(state("first"), Some(CallState::Ended));
        assert_eq!(state("last"), Some(CallState::Ended));
    }

    /// Calls out to sable and has them answer with `answer`.
    fn answered_with(
        session: &mut SessionState,
        answer: impl Fn(&str) -> String,
    ) -> (String, Vec<Action>) {
        let (call, _) = session.start_call("sable", false);
        let id = call.unwrap().id;
        let actions = session.on_line(&from("sable", &answer(&id)));
        (id, actions)
    }

    #[test]
    fn a_first_call_is_unverified_and_its_key_is_kept() {
        let mut session = session();
        let (_, actions) = answered_with(&mut session, |id| format!("accept {id} {HANDSHAKE}"));
        assert_eq!(only(&session).trust, Some(CallTrust::Unverified));
        let sable = identity_of("sable").public().to_vec();
        assert!(actions.iter().any(|action| matches!(
            action,
            Action::RememberCallKey { nick, key } if nick == "sable" && *key == sable
        )));
    }

    #[test]
    fn a_verified_key_makes_a_verified_call() {
        let mut session = session();
        let key = KnownKey {
            key: identity_of("sable").public().to_vec(),
            verified: true,
        };
        session.set_call_identity(Arc::new(identity_of("me")), vec![("Sable".into(), key)]);
        let (_, actions) = answered_with(&mut session, |id| format!("accept {id} {HANDSHAKE}"));
        assert_eq!(only(&session).trust, Some(CallTrust::Verified));
        assert!(!actions
            .iter()
            .any(|action| matches!(action, Action::RememberCallKey { .. })));
    }

    #[test]
    fn a_changed_key_is_refused_before_anything_is_sent() {
        let mut session = session();
        let key = KnownKey {
            key: identity_of("sable").public().to_vec(),
            verified: true,
        };
        session.set_call_identity(Arc::new(identity_of("me")), vec![("sable".into(), key)]);
        // Somebody in the middle seals with their own key.
        let (id, actions) = answered_with(&mut session, |id| {
            format!("accept {id} {}", identity_of("mallory").seal(id, HANDSHAKE))
        });
        let call = only(&session);
        assert_eq!(call.ended, Some(CallEndReason::KeyChanged));
        assert_eq!(call.trust, Some(CallTrust::KeyChanged));
        assert!(!actions
            .iter()
            .any(|action| matches!(action, Action::PrepareCall { .. })));
        assert_eq!(signals(&actions), [Signal::Hangup { id }]);
        assert!(notes(&actions)[0].contains("not the one you verified"));
    }

    #[test]
    fn verifying_marks_the_call_and_forgetting_unmarks_it() {
        let mut session = session();
        answered_with(&mut session, |id| format!("accept {id} {HANDSHAKE}"));
        let sable = identity_of("sable").public();
        let code = identity::code(&identity_of("me").public(), &sable);
        assert_eq!(only(&session).code, Some(code));

        let actions = session.verify_call_peer("Sable");
        assert_eq!(only(&session).trust, Some(CallTrust::Verified));
        assert!(actions.iter().any(|action| matches!(
            action,
            Action::VerifyCallKey { nick, key } if nick == "Sable" && *key == sable
        )));

        session.set_call_keys(Vec::new());
        assert_eq!(only(&session).trust, Some(CallTrust::Unverified));
    }

    #[test]
    fn verifying_after_a_changed_key_accepts_the_new_one() {
        let mut session = session();
        let key = KnownKey {
            key: identity_of("sable").public().to_vec(),
            verified: true,
        };
        session.set_call_identity(Arc::new(identity_of("me")), vec![("sable".into(), key)]);
        answered_with(&mut session, |id| {
            format!("accept {id} {}", identity_of("laptop").seal(id, HANDSHAKE))
        });
        let laptop = identity_of("laptop").public();
        assert_eq!(
            only(&session).code,
            Some(identity::code(&identity_of("me").public(), &laptop))
        );
        let actions = session.verify_call_peer("sable");
        assert!(actions.iter().any(|action| matches!(
            action,
            Action::VerifyCallKey { key, .. } if *key == laptop
        )));
        // The next call with the new key is a verified one.
        let (_, _) = answered_with(&mut session, |id| {
            format!("accept {id} {}", identity_of("laptop").seal(id, HANDSHAKE))
        });
        let latest = session.calls().pop().unwrap();
        assert_eq!(latest.trust, Some(CallTrust::Verified));
    }

    #[test]
    fn an_unsealed_or_forged_answer_is_dropped() {
        let mut session = session();
        let (_, actions) = answered_with(&mut session, |id| format!("accept {id} b3Vycw=="));
        assert!(!actions
            .iter()
            .any(|action| matches!(action, Action::PrepareCall { .. })));
        assert_eq!(only(&session).state, CallState::Calling);

        // Sealed for another call: replayed from somewhere else.
        let id = only(&session).id;
        let replayed = identity_of("sable").seal("other", HANDSHAKE);
        session.on_line(&from("sable", &format!("accept {id} {replayed}")));
        assert_eq!(only(&session).state, CallState::Calling);
    }

    #[test]
    fn a_call_says_how_long_it_lasted() {
        assert_eq!(clock(Duration::from_secs(252)), "4:12");
        assert_eq!(clock(Duration::from_secs(3852)), "1:04:12");
        assert_eq!(clock(Duration::from_secs(5)), "0:05");
    }
}
