//! Channel voice rooms: which channels have one and who is in each, as
//! metadata says, and this end's links to the people in the one it joined.
//!
//! The joiner offers to everyone already in the room with a `meet`, and each
//! answers with `connect`, or `full`. The media is somebody else's, as it is
//! for a call: `Action::RoomPeer` asks for a link's handshake and
//! `room_handshake` brings it back.

use std::time::{Duration, Instant};

use ircx_ipc::{CallTrust, IrcxEvent, MessageKind, RoomLink, RoomPerson, Sender, VoiceRoom};
use ircx_proto::{Message, MessageBuilder};
use uuid::Uuid;

use crate::call::{self, Signal, CONTEXT_TAG, DEFAULT_BOT, ROOM_KEY, VOICE_KEY};
use crate::calls::Unsealed;
use crate::server_room::{Server, VoiceSetting};
use crate::session::{Action, SessionState};

/// Everyone else a room may hold: five people in all.
const OTHERS: usize = 4;

/// How long a link may take to connect.
const LINK_FOR: Duration = Duration::from_secs(20);

/// How long someone who turned up in the room may take to offer. Two who
/// join at once may each miss the other's key and wait for the other's
/// offer; past this, this end offers, and a glare keeps the lower id.
const MEET_WITHIN: Duration = Duration::from_secs(5);

pub(crate) struct RoomRecord {
    /// What the media goes by.
    pub(crate) id: String,
    pub(crate) channel: String,
    pub(crate) key: String,
    muted: bool,
    deafened: bool,
    muted_before_deafened: bool,
    camera: bool,
    camera_problem: Option<String>,
    links: Vec<Link>,
    /// People in the room with no link yet, by folded nick: their nick, and
    /// when this end offers if they have not.
    waiting: Vec<(String, String, Instant)>,
    /// Set when a LiveKit server carries the room instead of links.
    pub(crate) server: Option<Server>,
}

struct Link {
    id: String,
    nick: String,
    folded: String,
    state: RoomLink,
    /// This end made the offer.
    ours: bool,
    /// The other end's handshake was handed on.
    answered: bool,
    deadline: Option<Instant>,
    speaking: bool,
    trust: Option<CallTrust>,
    /// The identity key their handshake was sealed with.
    pub(crate) key: Option<Vec<u8>>,
}

impl SessionState {
    pub fn voice_rooms(&self) -> Vec<VoiceRoom> {
        let mut rooms: Vec<VoiceRoom> = self
            .channels
            .keys()
            .filter_map(|key| self.voice_room(key))
            .collect();
        rooms.sort_by(|a, b| a.channel.cmp(&b.channel));
        rooms
    }

    fn voice_room(&self, key: &str) -> Option<VoiceRoom> {
        let channel = self.channels.get(key)?;
        if !channel.joined || self.metadata(&channel.name, VOICE_KEY).is_none() {
            return None;
        }
        let joined = self.room.as_ref().filter(|room| room.key == key);
        if let Some(server) = joined.and_then(|room| room.server.as_ref()) {
            let mut people = self.server_people(server);
            people.sort_by_key(|person| self.fold(&person.nick));
            let room = joined?;
            return Some(VoiceRoom {
                network: self.config.network.clone(),
                channel: channel.name.clone(),
                people,
                joined: true,
                muted: room.muted,
                deafened: room.deafened,
                camera: room.camera,
                server: Some(self.server_state(server)),
            });
        }
        let mut people: Vec<RoomPerson> = self
            .in_room(key)
            .into_iter()
            .map(|nick| {
                let folded = self.fold(&nick);
                let link = joined.and_then(|room| room.links.iter().find(|l| l.folded == folded));
                RoomPerson {
                    nick,
                    link: match (joined, link) {
                        (_, Some(link)) => link.state,
                        (Some(_), None) => RoomLink::Connecting,
                        (None, None) => RoomLink::None,
                    },
                    speaking: link.is_some_and(|link| link.speaking),
                    video: link.map(|link| link.id.clone()),
                    trust: link.and_then(|link| link.trust),
                    code: link
                        .and_then(|link| link.key.as_deref())
                        .and_then(|key| self.code_with(key)),
                    guest: false,
                }
            })
            .collect();
        people.sort_by_key(|person| self.fold(&person.nick));
        Some(VoiceRoom {
            network: self.config.network.clone(),
            channel: channel.name.clone(),
            people,
            joined: joined.is_some(),
            muted: joined.is_some_and(|room| room.muted),
            deafened: joined.is_some_and(|room| room.deafened),
            camera: joined.is_some_and(|room| room.camera),
            server: None,
        })
    }

    /// The members of a channel, this end left out, whose key names its room.
    fn in_room(&self, key: &str) -> Vec<String> {
        let Some(channel) = self.channels.get(key) else {
            return Vec::new();
        };
        channel
            .members
            .values()
            .filter(|member| !self.is_me(&member.nick))
            .filter(|member| {
                self.metadata(&member.nick, ROOM_KEY)
                    .is_some_and(|room| self.isupport.casemapping.equal(room, &channel.name))
            })
            .map(|member| member.nick.clone())
            .collect()
    }

    /// Emits every room that changed since the window was last told.
    pub(crate) fn refresh_voice_rooms(&mut self) {
        self.prune_room();
        let any = self
            .metadata
            .values()
            .any(|values| values.contains_key(VOICE_KEY));
        if !any && self.rooms_shown.is_empty() {
            return;
        }
        let keys: Vec<String> = self
            .channels
            .keys()
            .chain(self.rooms_shown.keys())
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        for key in keys {
            let now = self.voice_room(&key);
            if self.rooms_shown.get(&key) == now.as_ref() {
                continue;
            }
            let channel = match (&now, self.rooms_shown.get(&key), self.channels.get(&key)) {
                (Some(room), _, _) => room.channel.clone(),
                (None, Some(was), _) => was.channel.clone(),
                (None, None, Some(channel)) => channel.name.clone(),
                (None, None, None) => continue,
            };
            match &now {
                Some(room) => self.rooms_shown.insert(key, room.clone()),
                None => self.rooms_shown.remove(&key),
            };
            self.emit(IrcxEvent::VoiceRoomUpdated {
                network: self.config.network.clone(),
                channel,
                room: now.map(Box::new),
            });
        }
    }

    /// Gives a channel a voice room, peer to peer or on `server`, or takes it
    /// away. Only ops may.
    pub fn set_channel_voice(
        &mut self,
        channel: &str,
        on: bool,
        server: Option<&ircx_ipc::RoomServer>,
    ) -> Result<(), String> {
        if !self.metadata_enabled() {
            return Err(format!(
                "{} does not support voice rooms, which need draft/metadata-2",
                self.network_name()
            ));
        }
        let value = match (on, server) {
            (false, _) => None,
            (true, None) => Some("1".to_string()),
            (true, Some(server)) => Some(crate::server_room::voice_value(server)?),
        };
        match value {
            Some(value) => self.send_command("METADATA", &[channel, "SET", VOICE_KEY, &value]),
            None => self.send_command("METADATA", &[channel, "SET", VOICE_KEY]),
        }
        Ok(())
    }
}

impl SessionState {
    /// Joins a channel's voice room, leaving any other and holding any call.
    pub fn join_voice_room(&mut self, channel: &str) -> (Result<(), String>, Vec<Action>) {
        let joined = self.join_room(channel);
        (joined, self.room_drain())
    }

    fn join_room(&mut self, channel: &str) -> Result<(), String> {
        if !self.calls_available() || !self.metadata_enabled() {
            return Err(format!(
                "{} does not pass on what a voice room needs",
                self.network_name()
            ));
        }
        let key = self.fold(channel);
        let Some(state) = self.channels.get(&key).filter(|state| state.joined) else {
            return Err(format!("You are not in {channel}"));
        };
        let name = state.name.clone();
        let modes = state.modes.split(' ').next().unwrap_or_default();
        if modes.contains('s') || modes.contains('p') {
            return Err(format!(
                "{name} is secret or private, and ircx cannot join voice rooms there yet"
            ));
        }
        let Some(setting) = self.metadata(&name, VOICE_KEY).map(VoiceSetting::parse) else {
            return Err(format!("{name} has no voice room"));
        };
        if self.room.as_ref().is_some_and(|room| room.key == key) {
            return Ok(());
        }
        if setting.livekit.is_some() {
            self.leave_room(None);
            self.hold_others(None);
            let bot = setting.bot.unwrap_or_else(|| DEFAULT_BOT.to_string());
            self.set_own_metadata(ROOM_KEY, Some(&name));
            self.ask_for_token(&bot, &name);
            self.room = Some(RoomRecord {
                id: Uuid::new_v4().simple().to_string(),
                channel: name,
                key,
                muted: false,
                deafened: false,
                muted_before_deafened: false,
                camera: false,
                camera_problem: None,
                links: Vec::new(),
                waiting: Vec::new(),
                server: Some(Server::new(bot)),
            });
            return Ok(());
        }
        let present = self.in_room(&key);
        if present.len() >= OTHERS {
            return Err(format!("The voice room in {name} is full"));
        }
        self.leave_room(None);
        self.hold_others(None);

        let id = Uuid::new_v4().simple().to_string();
        self.set_own_metadata(ROOM_KEY, Some(&name));
        self.actions.push(Action::OpenRoom {
            room: id.clone(),
            channel: name.clone(),
        });
        let mut room = RoomRecord {
            id: id.clone(),
            channel: name,
            key,
            muted: false,
            deafened: false,
            muted_before_deafened: false,
            camera: false,
            camera_problem: None,
            links: Vec::new(),
            waiting: Vec::new(),
            server: None,
        };
        for nick in present {
            let link = new_link(&nick, self.fold(&nick), true);
            self.actions.push(Action::RoomPeer {
                room: id.clone(),
                link: link.id.clone(),
                remote: None,
            });
            room.links.push(link);
        }
        self.room = Some(room);
        Ok(())
    }

    pub fn leave_voice_room(&mut self) -> Vec<Action> {
        self.leave_room(None);
        self.room_drain()
    }

    pub fn set_room_muted(&mut self, muted: bool) -> Vec<Action> {
        if let Some(room) = self.room.as_mut() {
            if room.muted != muted && !room.deafened {
                room.muted = muted;
                let room = room.id.clone();
                self.actions.push(Action::MuteRoom { room, muted });
            }
        }
        self.room_drain()
    }

    /// Deafened hears nothing and says nothing; undeafened is muted again
    /// only if it was before.
    pub fn set_room_deafened(&mut self, deafened: bool) -> Vec<Action> {
        if let Some(room) = self.room.as_mut() {
            if room.deafened != deafened {
                room.deafened = deafened;
                let muted = match deafened {
                    true => {
                        room.muted_before_deafened = room.muted;
                        true
                    }
                    false => room.muted_before_deafened,
                };
                let id = room.id.clone();
                if room.muted != muted {
                    room.muted = muted;
                    self.actions.push(Action::MuteRoom {
                        room: id.clone(),
                        muted,
                    });
                }
                self.actions.push(Action::DeafenRoom { room: id, deafened });
            }
        }
        self.room_drain()
    }

    pub fn set_room_camera(&mut self, on: bool) -> Vec<Action> {
        if let Some(room) = self.room.as_mut().filter(|room| room.camera != on) {
            room.camera = on;
            let id = room.id.clone();
            self.actions.push(Action::RoomCamera { room: id, on });
        }
        self.room_drain()
    }

    /// The camera would not open or stopped; the room goes on without it.
    pub fn room_camera_failed(&mut self, problem: &str) -> Vec<Action> {
        let Some(room) = self.room.as_mut() else {
            return self.room_drain();
        };
        room.camera = false;
        if room.camera_problem.as_deref() == Some(problem) {
            return self.room_drain();
        }
        room.camera_problem = Some(problem.to_string());
        self.room_note(problem)
    }

    /// The key the room link to a folded nick was sealed with.
    pub(crate) fn room_key_of(&self, folded: &str) -> Option<Vec<u8>> {
        if let Some(key) = self.server_key_of(folded) {
            return Some(key);
        }
        self.room
            .as_ref()?
            .links
            .iter()
            .find(|link| link.folded == folded)?
            .key
            .clone()
    }

    /// Weighs each link's key against the known keys again.
    pub(crate) fn retrust_room(&mut self) {
        self.retrust_server();
        let Some(room) = self.room.as_mut() else {
            return;
        };
        for link in &mut room.links {
            if let Some(key) = link.key.as_ref() {
                link.trust = Some(crate::identity::trust(
                    self.call_keys.get(&link.folded),
                    key,
                ));
            }
        }
        self.refresh_voice_rooms();
    }

    /// The media's handshake for one link, ready to send.
    pub fn room_handshake(&mut self, link: &str, handshake: &str) -> Vec<Action> {
        let Some((channel, nick, ours)) = self.room.as_ref().and_then(|room| {
            let found = room.links.iter().find(|l| l.id == link)?;
            Some((room.channel.clone(), found.nick.clone(), found.ours))
        }) else {
            return self.room_drain();
        };
        let Some(handshake) = call::is_handshake(handshake)
            .then(|| self.seal(link, handshake))
            .flatten()
        else {
            self.link_lost(link);
            return self.room_drain();
        };
        let id = link.to_string();
        let signal = match ours {
            true => Signal::Meet { id, handshake },
            false => Signal::Connect { id, handshake },
        };
        self.send_room_signal(&nick, &channel, &signal);
        self.room_drain()
    }

    pub fn room_link_connected(&mut self, link: &str) -> Vec<Action> {
        if let Some(found) = self.link_mut(link) {
            found.state = RoomLink::Connected;
            found.deadline = None;
        }
        self.room_drain()
    }

    /// The media gave up on one link and let it go.
    pub fn room_link_failed(&mut self, link: &str) -> Vec<Action> {
        if let Some(found) = self.link_mut(link) {
            found.state = RoomLink::Unreachable;
            found.deadline = None;
            found.speaking = false;
        }
        self.room_drain()
    }

    /// The other end closed its link: it left.
    pub fn room_link_closed(&mut self, link: &str) -> Vec<Action> {
        if let Some(room) = self.room.as_mut() {
            room.links.retain(|l| l.id != link);
        }
        self.room_drain()
    }

    /// The room's media failed as a whole: a microphone that would not open.
    pub fn room_failed(&mut self, problem: Option<String>) -> Vec<Action> {
        if let Some(room) = &self.room {
            let note = match problem {
                Some(problem) => format!("Left the voice room in {}: {problem}", room.channel),
                None => format!("Left the voice room in {}: its sound stopped", room.channel),
            };
            self.leave_room(Some(note));
        }
        self.room_drain()
    }

    /// Something about the room's sound the person in it should know.
    pub fn room_note(&mut self, text: &str) -> Vec<Action> {
        if let Some(room) = &self.room {
            let target = self.canonical(&room.channel);
            let line = self.local_message(&target, MessageKind::Client, text.to_string());
            self.append(line);
        }
        self.room_drain()
    }

    /// Who is talking, by link, as the media hears it.
    pub fn room_speaking(&mut self, links: &[String]) -> Vec<Action> {
        self.server_speaking(links);
        if let Some(room) = self.room.as_mut() {
            for link in &mut room.links {
                link.speaking = links.contains(&link.id);
            }
        }
        self.room_drain()
    }

    pub(crate) fn expire_room(&mut self, now: Instant) {
        if self.room.as_ref().is_some_and(|room| room.server.is_some()) {
            self.expire_server(now);
            self.refresh_voice_rooms();
            return;
        }
        let due: Vec<String> = self
            .room
            .iter()
            .flat_map(|room| &room.links)
            .filter(|link| link.deadline.is_some_and(|at| at <= now))
            .map(|link| link.id.clone())
            .collect();
        for link in due {
            self.link_lost(&link);
        }
        let mut offers = Vec::new();
        if let Some(room) = self.room.as_mut() {
            let (due, waiting): (Vec<_>, Vec<_>) =
                room.waiting.drain(..).partition(|(_, _, at)| *at <= now);
            room.waiting = waiting;
            for (folded, nick, _) in due {
                if room.links.len() < OTHERS {
                    let link = new_link(&nick, folded, true);
                    offers.push(Action::RoomPeer {
                        room: room.id.clone(),
                        link: link.id.clone(),
                        remote: None,
                    });
                    room.links.push(link);
                }
            }
        }
        self.actions.extend(offers);
        self.refresh_voice_rooms();
    }

    /// A call line about a voice room, already past ignore and history.
    /// `false` when it is about no room, and so maybe about a call.
    pub(crate) fn room_signal(
        &mut self,
        message: &Message,
        sender: &Sender,
        signal: &Signal,
    ) -> bool {
        let folded = self.fold(&sender.nick);
        match signal {
            Signal::Meet { id, handshake } => {
                self.met(message, sender, id, handshake);
                true
            }
            Signal::Full { id } => {
                if self.link_from(id, &folded).is_some_and(|link| link.ours) {
                    let channel = self.room.as_ref().map(|room| room.channel.clone());
                    let note =
                        channel.map(|channel| format!("The voice room in {channel} is full"));
                    self.leave_room(note);
                }
                true
            }
            Signal::Connect { id, handshake } => {
                let Some(link) = self.link_from(id, &folded) else {
                    return false;
                };
                if !link.ours || link.answered {
                    return true;
                }
                let unsealed = self.unseal(&sender.nick, id, handshake);
                let Some(room) = self.room.as_mut() else {
                    return true;
                };
                let room_id = room.id.clone();
                let channel = room.channel.clone();
                let Some(link) = room.links.iter_mut().find(|link| &link.id == id) else {
                    return true;
                };
                match unsealed {
                    Unsealed::Open { packed, key, trust } => {
                        link.answered = true;
                        link.trust = Some(trust);
                        link.key = Some(key);
                        self.actions.push(Action::RoomPeerAnswer {
                            room: room_id,
                            link: id.clone(),
                            remote: packed,
                        });
                    }
                    Unsealed::Changed { key } => {
                        link.trust = Some(CallTrust::KeyChanged);
                        link.key = Some(key);
                        self.link_lost(id);
                        let hangup = Signal::Hangup { id: id.clone() };
                        self.send_room_signal(&sender.nick, &channel, &hangup);
                    }
                    Unsealed::Broken => {}
                }
                true
            }
            Signal::Hangup { id } => {
                if self.link_from(id, &folded).is_none() {
                    return false;
                }
                self.drop_link(id);
                true
            }
            _ => false,
        }
    }

    fn met(&mut self, message: &Message, sender: &Sender, id: &str, handshake: &str) {
        let Some(context) = message.tag(CONTEXT_TAG) else {
            return;
        };
        let folded = self.fold(&sender.nick);
        let Some(room) = self.room.as_ref().filter(|room| room.server.is_none()) else {
            return;
        };
        if room.key != self.fold(context)
            || !self
                .channels
                .get(&room.key)
                .is_some_and(|channel| channel.members.contains_key(&folded))
        {
            return;
        }
        if let Some(existing) = room.links.iter().find(|link| link.folded == folded) {
            // Both joined at once. Each side keeps the link whose id sorts
            // first, so both keep the same one.
            let glare = existing.ours && existing.state == RoomLink::Connecting;
            if glare && existing.id.as_str() < id {
                return;
            }
            let old = existing.id.clone();
            self.drop_link(&old);
        }
        let Some(room) = self.room.as_mut() else {
            return;
        };
        if room.links.len() >= OTHERS {
            let channel = room.channel.clone();
            self.send_room_signal(&sender.nick, &channel, &Signal::Full { id: id.into() });
            return;
        }
        let channel = room.channel.clone();
        let unsealed = self.unseal(&sender.nick, id, handshake);
        let Some(room) = self.room.as_mut() else {
            return;
        };
        let mut link = new_link(&sender.nick, folded, false);
        link.id = id.to_string();
        link.answered = true;
        match unsealed {
            Unsealed::Open { packed, key, trust } => {
                link.trust = Some(trust);
                link.key = Some(key);
                self.actions.push(Action::RoomPeer {
                    room: room.id.clone(),
                    link: id.to_string(),
                    remote: Some(packed),
                });
                room.links.push(link);
            }
            // Kept, unreachable, so the room says why there is no link.
            Unsealed::Changed { key } => {
                link.state = RoomLink::Unreachable;
                link.deadline = None;
                link.trust = Some(CallTrust::KeyChanged);
                link.key = Some(key);
                room.links.push(link);
                let hangup = Signal::Hangup { id: id.to_string() };
                self.send_room_signal(&sender.nick, &channel, &hangup);
            }
            Unsealed::Broken => {}
        }
    }

    /// Drops links to people who left the channel or the room, and leaves a
    /// room whose channel this end left or that lost its voice key.
    fn prune_room(&mut self) {
        let Some(room) = self.room.as_ref() else {
            return;
        };
        let channel_ok = self
            .channels
            .get(&room.key)
            .is_some_and(|channel| channel.joined)
            && self.metadata(&room.channel, VOICE_KEY).is_some();
        let server_gone = room.server.is_some()
            && self
                .metadata(&room.channel, VOICE_KEY)
                .is_none_or(|value| VoiceSetting::parse(value).livekit.is_none());
        if !channel_ok || server_gone {
            let note = format!("Left the voice room in {}", room.channel);
            self.leave_room(Some(note));
            return;
        }
        if room.server.is_some() {
            return;
        }
        let present: Vec<String> = self
            .in_room(&room.key)
            .iter()
            .map(|n| self.fold(n))
            .collect();
        let gone: Vec<String> = room
            .links
            .iter()
            .filter(|link| !present.contains(&link.folded))
            .map(|link| link.id.clone())
            .collect();
        for link in gone {
            self.drop_link(&link);
        }
        let now = Instant::now();
        let unlinked: Vec<(String, String)> = self
            .room
            .as_ref()
            .map(|room| {
                self.in_room(&room.key)
                    .into_iter()
                    .map(|nick| (self.fold(&nick), nick))
                    .filter(|(folded, _)| !room.links.iter().any(|link| &link.folded == folded))
                    .collect()
            })
            .unwrap_or_default();
        if let Some(room) = self.room.as_mut() {
            room.waiting
                .retain(|(folded, _, _)| unlinked.iter().any(|(f, _)| f == folded));
            for (folded, nick) in unlinked {
                if !room.waiting.iter().any(|(f, _, _)| *f == folded) {
                    room.waiting.push((folded, nick, now + MEET_WITHIN));
                }
            }
        }
    }

    pub(crate) fn room_peer_renamed(&mut self, old: &str, new: &str) {
        let (old, folded) = (self.fold(old), self.fold(new));
        if let Some(room) = self.room.as_mut() {
            for link in room.links.iter_mut().filter(|link| link.folded == old) {
                link.folded = folded.clone();
                link.nick = new.to_string();
            }
        }
    }

    /// Leaves the room for a call with one person.
    pub(crate) fn leave_room_for_call(&mut self, peer: &str) {
        if let Some(room) = &self.room {
            let note = format!(
                "Left the voice room in {} for the call with {peer}",
                room.channel
            );
            self.leave_room(Some(note));
        }
    }

    /// The network went: the room's people can no longer be found or told.
    pub(crate) fn room_disconnected(&mut self) {
        if let Some(room) = self.room.take() {
            self.actions.push(Action::CloseRoom { room: room.id });
        }
    }

    pub(crate) fn leave_room(&mut self, note: Option<String>) {
        let Some(room) = self.room.take() else {
            return;
        };
        for link in room
            .links
            .iter()
            .filter(|link| link.state == RoomLink::Connecting)
        {
            self.send_room_signal(
                &link.nick,
                &room.channel,
                &Signal::Hangup {
                    id: link.id.clone(),
                },
            );
        }
        self.set_own_metadata(ROOM_KEY, None);
        self.actions.push(Action::CloseRoom { room: room.id });
        if let Some(note) = note {
            let target = self.canonical(&room.channel);
            let line = self.local_message(&target, MessageKind::Client, note);
            self.append(line);
        }
        self.refresh_voice_rooms();
    }

    fn room_drain(&mut self) -> Vec<Action> {
        self.refresh_voice_rooms();
        self.drain()
    }

    fn link_lost(&mut self, link: &str) {
        let Some(room) = self.room.as_mut() else {
            return;
        };
        let Some(found) = room.links.iter_mut().find(|l| l.id == link) else {
            return;
        };
        found.state = RoomLink::Unreachable;
        found.deadline = None;
        found.speaking = false;
        let room = room.id.clone();
        self.actions.push(Action::RoomPeerGone {
            room,
            link: link.to_string(),
        });
    }

    fn drop_link(&mut self, link: &str) {
        let Some(room) = self.room.as_mut() else {
            return;
        };
        let before = room.links.len();
        room.links.retain(|l| l.id != link);
        if room.links.len() != before {
            let room = room.id.clone();
            self.actions.push(Action::RoomPeerGone {
                room,
                link: link.to_string(),
            });
        }
    }

    fn link_from(&self, id: &str, folded: &str) -> Option<&Link> {
        self.room
            .as_ref()?
            .links
            .iter()
            .find(|link| link.id == id && link.folded == folded)
    }

    fn link_mut(&mut self, id: &str) -> Option<&mut Link> {
        self.room.as_mut()?.links.iter_mut().find(|l| l.id == id)
    }

    fn send_room_signal(&mut self, nick: &str, channel: &str, signal: &Signal) {
        if !self.registered {
            return;
        }
        if let Ok(line) = MessageBuilder::new("TAGMSG")
            .tag(call::TAG, Some(signal.to_value()))
            .tag(CONTEXT_TAG, Some(channel.to_string()))
            .param(nick)
            .build()
        {
            self.send_line(line.to_line());
        }
    }
}

fn new_link(nick: &str, folded: String, ours: bool) -> Link {
    Link {
        id: Uuid::new_v4().simple().to_string(),
        nick: nick.to_string(),
        folded,
        state: RoomLink::Connecting,
        ours,
        answered: false,
        deadline: Some(Instant::now() + LINK_FOR),
        speaking: false,
        trust: None,
        key: None,
    }
}

#[cfg(test)]
mod tests {
    use ircx_ipc::IrcxEvent;

    use super::*;
    use crate::calls::tests::session;
    use crate::Action;

    fn with_rooms() -> SessionState {
        let mut session = session();
        session.caps.record_available("draft/metadata-2");
        session.caps.ack("draft/metadata-2");
        session.on_line(":me!u@h JOIN #dev");
        session.on_line(":ergo.test 353 me = #dev :@me Ann bob");
        session.on_line(":ergo.test 366 me #dev :End of NAMES list");
        session
    }

    fn rooms_said(actions: &[Action]) -> Vec<(String, Option<Vec<String>>)> {
        actions
            .iter()
            .filter_map(|action| match action {
                Action::Emit(event) => match event.as_ref() {
                    IrcxEvent::VoiceRoomUpdated { channel, room, .. } => Some((
                        channel.clone(),
                        room.as_ref()
                            .map(|room| room.people.iter().map(|p| p.nick.clone()).collect()),
                    )),
                    _ => None,
                },
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_channel_without_the_key_has_no_room() {
        let mut session = with_rooms();
        session.on_line(&format!(":ergo.test 761 * Ann {ROOM_KEY} * #dev"));
        assert!(session.voice_rooms().is_empty());
    }

    #[test]
    fn an_opted_in_channel_lists_who_is_in_its_room() {
        let mut session = with_rooms();
        let actions = session.on_line(&format!(":ergo.test 761 * #dev {VOICE_KEY} * 1"));
        assert_eq!(rooms_said(&actions), vec![("#dev".into(), Some(vec![]))]);
        let actions = session.on_line(&format!(":ergo.test 761 * Ann {ROOM_KEY} * #DEV"));
        assert_eq!(
            rooms_said(&actions),
            vec![("#dev".into(), Some(vec!["Ann".into()]))]
        );
        let actions = session.on_line(&format!(":ergo.test 761 * bob {ROOM_KEY} * #elsewhere"));
        assert!(rooms_said(&actions).is_empty());
        assert_eq!(session.voice_rooms()[0].people.len(), 1);
    }

    #[test]
    fn the_join_batch_before_names_still_fills_the_room() {
        let mut session = session();
        session.caps.record_available("draft/metadata-2");
        session.caps.ack("draft/metadata-2");
        session.on_line(":me!u@h JOIN #dev");
        session.on_line(&format!(":ergo.test 761 * #dev {VOICE_KEY} * 1"));
        session.on_line(&format!(":ergo.test 761 * Ann {ROOM_KEY} * #dev"));
        let mut actions = session.on_line(":ergo.test 353 me = #dev :me Ann");
        actions.extend(session.on_line(":ergo.test 366 me #dev :End"));
        assert_eq!(
            rooms_said(&actions).last(),
            Some(&("#dev".into(), Some(vec!["Ann".into()])))
        );
    }

    #[test]
    fn leaving_and_losing_the_key_take_the_room_away() {
        let mut session = with_rooms();
        session.on_line(&format!(":ergo.test 761 * #dev {VOICE_KEY} * 1"));
        session.on_line(&format!(":ergo.test 761 * Ann {ROOM_KEY} * #dev"));
        let actions = session.on_line(":Ann!u@h QUIT :bye");
        assert_eq!(rooms_said(&actions), vec![("#dev".into(), Some(vec![]))]);
        let actions = session.on_line(&format!(":ergo.test 766 * #dev {VOICE_KEY} :Key deleted"));
        assert_eq!(rooms_said(&actions), vec![("#dev".into(), None)]);
    }

    #[test]
    fn a_disconnect_takes_every_room_away() {
        let mut session = with_rooms();
        session.on_line(&format!(":ergo.test 761 * #dev {VOICE_KEY} * 1"));
        let actions = session.on_disconnected("gone");
        assert_eq!(rooms_said(&actions), vec![("#dev".into(), None)]);
    }

    #[test]
    fn an_op_opts_a_channel_in_and_out() {
        let mut session = with_rooms();
        session.drain();
        session.set_channel_voice("#dev", true, None).unwrap();
        session.set_channel_voice("#dev", false, None).unwrap();
        let server = ircx_ipc::RoomServer {
            url: "wss://lk.example".into(),
            bot: None,
            guests: true,
        };
        session.set_channel_voice("#dev", true, Some(&server)).unwrap();
        let lines: Vec<String> = session
            .drain()
            .into_iter()
            .filter_map(|action| match action {
                Action::Send { line, .. } => Some(line),
                _ => None,
            })
            .collect();
        assert_eq!(
            lines,
            vec![
                format!("METADATA #dev SET {VOICE_KEY} 1"),
                format!("METADATA #dev SET {VOICE_KEY}"),
                format!("METADATA #dev SET {VOICE_KEY} :livekit=wss://lk.example guests"),
            ]
        );
    }

    #[test]
    fn without_metadata_a_channel_cannot_get_a_room() {
        let mut session = session();
        assert!(session.set_channel_voice("#dev", true, None).is_err());
    }

    mod signalling {
        use super::*;
        use crate::call::{self, Signal, CONTEXT_TAG};
        use crate::calls::tests::{from, identity_of, HANDSHAKE};
        use ircx_proto::Message;

        fn opted_in(people: &[&str]) -> SessionState {
            let mut session = with_rooms();
            session.on_line(&format!(":ergo.test 761 * #dev {VOICE_KEY} * 1"));
            for nick in people {
                session.on_line(&format!(":ergo.test 761 * {nick} {ROOM_KEY} * #dev"));
            }
            session.drain();
            session
        }

        fn in_room(session: &mut SessionState) -> Vec<Action> {
            let (joined, actions) = session.join_voice_room("#dev");
            joined.unwrap();
            actions
        }

        fn sent(actions: &[Action]) -> Vec<Message> {
            actions
                .iter()
                .filter_map(|action| match action {
                    Action::Send { line, .. } => Message::parse(line).ok(),
                    _ => None,
                })
                .collect()
        }

        fn signals(actions: &[Action]) -> Vec<(String, Signal)> {
            sent(actions)
                .into_iter()
                .filter_map(|message| {
                    let signal = message.tag(call::TAG).and_then(call::parse)?;
                    Some((message.param(0)?.to_string(), signal))
                })
                .collect()
        }

        fn links(actions: &[Action]) -> Vec<(String, Option<String>)> {
            actions
                .iter()
                .filter_map(|action| match action {
                    Action::RoomPeer { link, remote, .. } => Some((link.clone(), remote.clone())),
                    _ => None,
                })
                .collect()
        }

        fn gone(actions: &[Action]) -> Vec<String> {
            actions
                .iter()
                .filter_map(|action| match action {
                    Action::RoomPeerGone { link, .. } => Some(link.clone()),
                    _ => None,
                })
                .collect()
        }

        fn meet(nick: &str, id: &str, channel: &str) -> String {
            format!(
                "@{CONTEXT_TAG}={channel};{}",
                &from(nick, &format!("meet {id} {HANDSHAKE}"))[1..]
            )
        }

        fn room(session: &SessionState) -> VoiceRoom {
            session.voice_rooms().remove(0)
        }

        #[test]
        fn joining_offers_to_everyone_already_there() {
            let mut session = opted_in(&["Ann", "bob"]);
            let actions = in_room(&mut session);
            let lines: Vec<String> = sent(&actions).iter().map(|m| m.raw.clone()).collect();
            assert!(lines
                .iter()
                .any(|l| l == &format!("METADATA * SET {ROOM_KEY} #dev")));
            assert!(actions.iter().any(|a| matches!(a, Action::OpenRoom { .. })));
            let made = links(&actions);
            assert_eq!(made.len(), 2);
            assert!(made.iter().all(|(_, remote)| remote.is_none()));
            let shown = room(&session);
            assert!(shown.joined);
            assert!(shown.people.iter().all(|p| p.link == RoomLink::Connecting));

            let actions = session.room_handshake(&made[0].0, HANDSHAKE);
            let message = &sent(&actions)[0];
            assert_eq!(message.tag(CONTEXT_TAG), Some("#dev"));
            assert!(matches!(
                signals(&actions)[0].1,
                Signal::Meet { ref id, .. } if id == &made[0].0
            ));
        }

        #[test]
        fn a_connect_completes_the_offer_once() {
            let mut session = opted_in(&["Ann"]);
            let link = links(&in_room(&mut session))[0].0.clone();
            session.room_handshake(&link, HANDSHAKE);
            let answered = |actions: &[Action]| {
                actions
                    .iter()
                    .filter(|a| matches!(a, Action::RoomPeerAnswer { .. }))
                    .count()
            };
            let line = from("Ann", &format!("connect {link} {HANDSHAKE}"));
            assert_eq!(answered(&session.on_line(&line)), 1);
            assert_eq!(answered(&session.on_line(&line)), 0);
            session.room_link_connected(&link);
            assert_eq!(room(&session).people[0].link, RoomLink::Connected);
        }

        #[test]
        fn a_meet_is_answered_with_a_connect() {
            let mut session = opted_in(&[]);
            in_room(&mut session);
            session.on_line(&format!(":ergo.test 761 * Ann {ROOM_KEY} * #dev"));
            let actions = session.on_line(&meet("Ann", "abc", "#dev"));
            assert_eq!(
                links(&actions),
                vec![("abc".into(), Some(HANDSHAKE.into()))]
            );
            let actions = session.room_handshake("abc", HANDSHAKE);
            assert!(matches!(
                &signals(&actions)[..],
                [(to, Signal::Connect { id, .. })] if to == "Ann" && id == "abc"
            ));
        }

        #[test]
        fn a_meet_sealed_by_a_changed_key_is_refused() {
            let mut session = opted_in(&[]);
            let key = ircx_store::KnownKey {
                key: identity_of("ann").public().to_vec(),
                verified: true,
            };
            session.set_call_identity(
                std::sync::Arc::new(identity_of("me")),
                vec![("Ann".into(), key)],
            );
            in_room(&mut session);
            session.on_line(&format!(":ergo.test 761 * Ann {ROOM_KEY} * #dev"));
            let forged = identity_of("mallory").seal("abc", HANDSHAKE);
            let line = format!(
                "@{CONTEXT_TAG}=#dev;{}",
                &from("Ann", &format!("meet abc {forged}"))[1..]
            );
            let actions = session.on_line(&line);
            assert!(links(&actions).is_empty());
            assert!(matches!(
                &signals(&actions)[..],
                [(to, Signal::Hangup { id })] if to == "Ann" && id == "abc"
            ));
            let ann = room(&session).people.remove(0);
            assert_eq!(ann.link, RoomLink::Unreachable);
            assert_eq!(ann.trust, Some(CallTrust::KeyChanged));
        }

        #[test]
        fn a_meet_about_no_room_of_ours_is_dropped() {
            let mut session = opted_in(&["Ann"]);
            assert!(links(&session.on_line(&meet("Ann", "abc", "#dev"))).is_empty());
            in_room(&mut session);
            assert!(links(&session.on_line(&meet("Ann", "abc", "#other"))).is_empty());
            let bare = from("Ann", &format!("meet abc {HANDSHAKE}"));
            assert!(links(&session.on_line(&bare)).is_empty());
            assert!(links(&session.on_line(&meet("stranger", "abc", "#dev"))).is_empty());
        }

        #[test]
        fn a_full_room_cannot_be_joined_and_turns_a_sixth_away() {
            let mut session = with_rooms();
            session.on_line(":ergo.test 353 me = #dev :@me Ann bob c d e");
            session.on_line(":ergo.test 366 me #dev :End of NAMES list");
            session.on_line(&format!(":ergo.test 761 * #dev {VOICE_KEY} * 1"));
            for nick in ["Ann", "bob", "c", "d"] {
                session.on_line(&format!(":ergo.test 761 * {nick} {ROOM_KEY} * #dev"));
            }
            assert!(session.join_voice_room("#dev").0.is_err());

            session.on_line(&format!(":ergo.test 766 * d {ROOM_KEY} :Key deleted"));
            in_room(&mut session);
            session.on_line(&format!(":ergo.test 761 * d {ROOM_KEY} * #dev"));
            assert_eq!(
                links(&session.on_line(&meet("d", "fifth", "#dev"))).len(),
                1
            );
            session.on_line(&format!(":ergo.test 761 * e {ROOM_KEY} * #dev"));
            let actions = session.on_line(&meet("e", "sixth", "#dev"));
            assert!(matches!(
                &signals(&actions)[..],
                [(to, Signal::Full { id })] if to == "e" && id == "sixth"
            ));
        }

        #[test]
        fn being_told_the_room_is_full_leaves_it() {
            let mut session = opted_in(&["Ann"]);
            let link = links(&in_room(&mut session))[0].0.clone();
            let actions = session.on_line(&from("Ann", &format!("full {link}")));
            assert!(actions
                .iter()
                .any(|a| matches!(a, Action::CloseRoom { .. })));
            assert!(!room(&session).joined);
        }

        #[test]
        fn when_two_join_at_once_both_keep_the_lower_id() {
            let mut session = opted_in(&["Ann"]);
            let ours = links(&in_room(&mut session))[0].0.clone();
            assert!(links(&session.on_line(&meet("Ann", "zzzz", "#dev"))).is_empty());
            let actions = session.on_line(&meet("Ann", "0", "#dev"));
            assert_eq!(gone(&actions), vec![ours]);
            assert_eq!(links(&actions), vec![("0".into(), Some(HANDSHAKE.into()))]);
        }

        #[test]
        fn leaving_clears_the_key_and_tells_who_never_connected() {
            let mut session = opted_in(&["Ann", "bob"]);
            let made = links(&in_room(&mut session));
            session.room_link_connected(&made[0].0);
            let actions = session.leave_voice_room();
            let hangups: Vec<_> = signals(&actions)
                .into_iter()
                .filter(|(_, s)| matches!(s, Signal::Hangup { .. }))
                .collect();
            assert_eq!(hangups.len(), 1);
            assert!(sent(&actions)
                .iter()
                .any(|m| m.raw == format!("METADATA * SET {ROOM_KEY}")));
            assert!(actions
                .iter()
                .any(|a| matches!(a, Action::CloseRoom { .. })));
            assert!(!room(&session).joined);
        }

        #[test]
        fn someone_leaving_the_room_or_the_channel_drops_their_link() {
            let mut session = opted_in(&["Ann", "bob"]);
            in_room(&mut session);
            let actions = session.on_line(&format!(":ergo.test 766 * Ann {ROOM_KEY} :Key deleted"));
            assert_eq!(gone(&actions).len(), 1);
            let actions = session.on_line(":bob!u@h PART #dev");
            assert_eq!(gone(&actions).len(), 1);
            assert!(room(&session).people.is_empty());
        }

        #[test]
        fn someone_who_turns_up_without_offering_is_offered_to() {
            let mut session = opted_in(&[]);
            in_room(&mut session);
            session.on_line(&format!(":ergo.test 761 * Ann {ROOM_KEY} * #dev"));
            let soon = session.expire_calls(Instant::now() + Duration::from_secs(1));
            assert!(links(&soon).is_empty(), "Ann may still be offering");

            let meet = meet("Ann", "m1", "#dev");
            assert_eq!(links(&session.on_line(&meet)).len(), 1);
            let later = session.expire_calls(Instant::now() + MEET_WITHIN + Duration::from_secs(1));
            assert!(links(&later).is_empty(), "Ann's offer made the link");

            session.on_line(&format!(":ergo.test 761 * bob {ROOM_KEY} * #dev"));
            let later = session.expire_calls(Instant::now() + MEET_WITHIN + Duration::from_secs(1));
            let made = links(&later);
            assert_eq!(made.len(), 1);
            assert!(made[0].1.is_none(), "bob never offered, so this end does");
        }

        #[test]
        fn a_link_that_never_connects_is_shown_unreachable() {
            let mut session = opted_in(&["Ann"]);
            in_room(&mut session);
            let actions = session.expire_calls(Instant::now() + LINK_FOR + Duration::from_secs(1));
            assert_eq!(gone(&actions).len(), 1);
            assert_eq!(room(&session).people[0].link, RoomLink::Unreachable);
        }

        #[test]
        fn deafening_mutes_and_undeafening_gives_the_mute_back() {
            let mut session = opted_in(&[]);
            in_room(&mut session);
            session.set_room_deafened(true);
            assert!(room(&session).muted && room(&session).deafened);
            session.set_room_muted(false);
            assert!(room(&session).muted);
            session.set_room_deafened(false);
            assert!(!room(&session).muted);
        }

        #[test]
        fn the_camera_comes_on_once_and_a_failed_one_goes_off() {
            let mut session = opted_in(&["ann"]);
            in_room(&mut session);
            assert!(
                room(&session).people[0].video.is_some(),
                "the link marks ann's pictures"
            );
            let on = session.set_room_camera(true);
            assert!(on
                .iter()
                .any(|a| matches!(a, Action::RoomCamera { on: true, .. })));
            assert!(room(&session).camera);
            assert!(session
                .set_room_camera(true)
                .iter()
                .all(|a| !matches!(a, Action::RoomCamera { .. })));
            session.room_camera_failed("The camera could not be opened");
            assert!(!room(&session).camera);
        }

        #[test]
        fn the_same_camera_problem_is_said_once_per_room() {
            let said = |actions: &[Action]| {
                actions.iter().any(|a| {
                    matches!(a, Action::Emit(event)
                        if matches!(event.as_ref(), IrcxEvent::MessagesAppended { .. }))
                })
            };
            let mut session = opted_in(&["ann"]);
            in_room(&mut session);
            assert!(said(&session.room_camera_failed("No camera was found")));
            session.set_room_camera(true);
            assert!(!said(&session.room_camera_failed("No camera was found")));
            assert!(!room(&session).camera);
            assert!(said(&session.room_camera_failed("Your camera stopped")));
        }

        #[test]
        fn only_an_opted_in_open_channel_has_a_room_to_join() {
            let mut session = with_rooms();
            assert!(session.join_voice_room("#dev").0.is_err());
            session.on_line(&format!(":ergo.test 761 * #dev {VOICE_KEY} * 1"));
            session.on_line(":ergo.test 324 me #dev +ns");
            assert!(session.join_voice_room("#dev").0.is_err());
            assert!(session.join_voice_room("#nowhere").0.is_err());
        }

        #[test]
        fn accepting_a_call_leaves_the_room() {
            let mut session = opted_in(&["Ann"]);
            in_room(&mut session);
            session.on_line(&from("sable", "ring c1 2 audio"));
            let (answered, actions) = session.accept_call("c1", false);
            answered.unwrap();
            assert!(actions
                .iter()
                .any(|a| matches!(a, Action::CloseRoom { .. })));
            assert!(!room(&session).joined);
        }

        #[test]
        fn joining_another_room_leaves_the_first() {
            let mut session = opted_in(&[]);
            in_room(&mut session);
            session.on_line(":me!u@h JOIN #ops");
            session.on_line(":ergo.test 366 me #ops :End");
            session.on_line(&format!(":ergo.test 761 * #ops {VOICE_KEY} * 1"));
            let (joined, actions) = session.join_voice_room("#ops");
            joined.unwrap();
            let closed = actions
                .iter()
                .filter(|a| matches!(a, Action::CloseRoom { .. }))
                .count();
            assert_eq!(closed, 1);
            assert!(session
                .voice_rooms()
                .iter()
                .any(|r| r.channel == "#ops" && r.joined));
        }

        #[test]
        fn a_disconnect_closes_the_room() {
            let mut session = opted_in(&[]);
            in_room(&mut session);
            let actions = session.on_disconnected("gone");
            assert!(actions
                .iter()
                .any(|a| matches!(a, Action::CloseRoom { .. })));
        }
    }

    /// Three sessions with real media on loopback, their lines carried by a
    /// stand-in for the server: each joins in turn, and all three link up.
    mod live {
        use std::net::{IpAddr, Ipv4Addr};

        use ircx_media::{Addresses, AudioEnds, AudioPorts, CallMedia, CallSetup, MediaEvent};
        use ircx_proto::Message;
        use tokio::sync::mpsc;

        use super::*;

        struct Side {
            nick: &'static str,
            session: SessionState,
            media: Option<(CallMedia, AudioEnds)>,
            events: Option<mpsc::UnboundedReceiver<MediaEvent>>,
        }

        fn side(nick: &'static str) -> Side {
            let mut session = session();
            session.caps.record_available("draft/metadata-2");
            session.caps.ack("draft/metadata-2");
            session.on_line(&format!(":ergo.test 001 {nick} :Welcome"));
            session.on_line(&format!(":{nick}!u@h JOIN #dev"));
            session.on_line(&format!(":ergo.test 353 {nick} = #dev :ann bob cat"));
            session.on_line(&format!(":ergo.test 366 {nick} #dev :End"));
            session.on_line(&format!(":ergo.test 761 * #dev {VOICE_KEY} * 1"));
            session.drain();
            Side {
                nick,
                session,
                media: None,
                events: None,
            }
        }

        /// Carries one side's actions: lines to the others as the server
        /// would, and room actions to its media.
        fn carry(sides: &mut [Side], from: usize, actions: Vec<Action>) {
            let mut queue = vec![(from, actions)];
            while let Some((at, actions)) = queue.pop() {
                let nick = sides[at].nick;
                for action in actions {
                    match action {
                        Action::Send { line, .. } => {
                            let Ok(message) = Message::parse(&line) else {
                                continue;
                            };
                            let command = match &message.command {
                                ircx_proto::Command::Named(name) => name.as_str(),
                                ircx_proto::Command::Numeric(_) => "",
                            };
                            match command {
                                "METADATA" => {
                                    let relayed = match message.param(3) {
                                        Some(value) => {
                                            format!(":ergo.test 761 * {nick} {ROOM_KEY} * {value}")
                                        }
                                        None => format!(":ergo.test 766 * {nick} {ROOM_KEY} :gone"),
                                    };
                                    for (other, side) in sides.iter_mut().enumerate() {
                                        queue.push((other, side.session.on_line(&relayed)));
                                    }
                                }
                                "TAGMSG" => {
                                    let to = message.param(0).unwrap_or_default();
                                    let (tags, rest) = line.split_once(' ').unwrap();
                                    let relayed = format!("{tags} :{nick}!u@h {rest}");
                                    if let Some(other) = sides.iter().position(|s| s.nick == to) {
                                        let out = sides[other].session.on_line(&relayed);
                                        queue.push((other, out));
                                    }
                                }
                                _ => {}
                            }
                        }
                        Action::OpenRoom { room, .. } => {
                            let (events, heard) = mpsc::unbounded_channel();
                            let (ports, ends) = AudioPorts::pair();
                            let setup = CallSetup {
                                id: room,
                                addresses: Addresses::Only(vec![IpAddr::V4(Ipv4Addr::LOCALHOST)]),
                                stun: None,
                                turn: None,
                                relay_only: false,
                                video: None,
                            };
                            sides[at].media = Some((ircx_media::start(setup, ports, events), ends));
                            sides[at].events = Some(heard);
                        }
                        Action::RoomPeer { link, remote, .. } => {
                            if let Some((media, _)) = &sides[at].media {
                                media.add_peer(link, remote);
                            }
                        }
                        Action::RoomPeerAnswer { link, remote, .. } => {
                            if let Some((media, _)) = &sides[at].media {
                                media.complete(link, remote);
                            }
                        }
                        Action::RoomPeerGone { link, .. } => {
                            if let Some((media, _)) = &sides[at].media {
                                media.remove_peer(link);
                            }
                        }
                        Action::CloseRoom { .. } => sides[at].media = None,
                        _ => {}
                    }
                }
            }
        }

        /// Hands each side's media events to its session.
        fn hear(sides: &mut [Side]) {
            for at in 0..sides.len() {
                let mut happened = Vec::new();
                if let Some(events) = sides[at].events.as_mut() {
                    while let Ok(event) = events.try_recv() {
                        happened.push(event);
                    }
                }
                for event in happened {
                    let session = &mut sides[at].session;
                    let actions = match event {
                        MediaEvent::Handshake {
                            peer, handshake, ..
                        } => session.room_handshake(&peer, &handshake),
                        MediaEvent::Connected { peer, .. } => session.room_link_connected(&peer),
                        MediaEvent::Closed { peer, .. } => session.room_link_closed(&peer),
                        MediaEvent::Failed {
                            peer: Some(peer), ..
                        } => session.room_link_failed(&peer),
                        MediaEvent::Failed { why, .. } => panic!("{why}"),
                        _ => Vec::new(),
                    };
                    carry(sides, at, actions);
                }
            }
        }

        fn connected(side: &Side) -> usize {
            side.session.voice_rooms()[0]
                .people
                .iter()
                .filter(|person| person.link == RoomLink::Connected)
                .count()
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn three_join_in_turn_and_all_link_up() {
            let mut sides = vec![side("ann"), side("bob"), side("cat")];
            for at in 0..sides.len() {
                let (joined, actions) = sides[at].session.join_voice_room("#dev");
                joined.unwrap();
                carry(&mut sides, at, actions);
                for _ in 0..20 {
                    hear(&mut sides);
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            }
            let until = Instant::now() + Duration::from_secs(15);
            while sides.iter().any(|side| connected(side) < 2) {
                assert!(Instant::now() < until, "rooms never linked up");
                hear(&mut sides);
                tokio::time::sleep(Duration::from_millis(20)).await;
            }

            let actions = sides[2].session.leave_voice_room();
            carry(&mut sides, 2, actions);
            for side in &sides[..2] {
                assert_eq!(side.session.voice_rooms()[0].people.len(), 1);
            }
        }
    }
}
