//! Voice rooms a LiveKit server carries, as the platform's room spec has
//! them: a token from the channel's room bot, then the room's key passed from
//! someone already in it, signed with each end's identity key and sealed for
//! one exchange.

use std::time::{Duration, Instant};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ircx_ipc::{CallTrust, MessageKind, RoomLink, RoomPerson, Sender, ServerStage};
use ircx_proto::{Message, MessageBuilder};
use ircx_store::KnownKey;
use ring::agreement::{self, EphemeralPrivateKey, UnparsedPublicKey, X25519};
use ring::rand::{SecureRandom, SystemRandom};
use ring::{aead, hkdf};

use crate::call::{ROOMKEY_TAG, ROOM_TAG};
use crate::identity;
use crate::session::{Action, SessionState};

/// How long the bot has to answer a token request.
const TOKEN_WITHIN: Duration = Duration::from_secs(10);

/// How long someone asked for the room key has to answer.
const KEY_WITHIN: Duration = Duration::from_secs(5);

/// Asks of one person before trying the next.
const ASKS_EACH: usize = 3;

const KEY_LEN: usize = 32;
const CONTEXT: &str = "room-key-v1";

/// The words of a channel's voice key.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct VoiceSetting {
    pub(crate) livekit: Option<String>,
    pub(crate) bot: Option<String>,
    pub(crate) guests: bool,
}

impl VoiceSetting {
    pub(crate) fn parse(value: &str) -> Self {
        let mut setting = VoiceSetting::default();
        for word in value.split_whitespace() {
            if let Some(url) = word.strip_prefix("livekit=") {
                setting.livekit = Some(url.to_string()).filter(|u| !u.is_empty());
            } else if let Some(bot) = word.strip_prefix("bot=") {
                setting.bot = Some(bot.to_string()).filter(|b| !b.is_empty());
            } else if word == "guests" {
                setting.guests = true;
            }
        }
        setting
    }
}

/// The voice key's value for a room on `server`.
pub(crate) fn voice_value(server: &ircx_ipc::RoomServer) -> Result<String, String> {
    let url = server.url.trim();
    let scheme_ok = url.starts_with("wss://") || url.starts_with("ws://");
    if !scheme_ok || url.len() <= "wss://".len() || url.contains(char::is_whitespace) {
        return Err("The server's address has to start with wss:// (or ws:// on a test network)".into());
    }
    let mut value = format!("livekit={url}");
    if let Some(bot) = server.bot.as_deref().map(str::trim).filter(|b| !b.is_empty()) {
        if bot.contains(char::is_whitespace) || bot.starts_with(['#', ':']) {
            return Err(format!("{bot} is not a nick"));
        }
        value.push_str(&format!(" bot={bot}"));
    }
    if server.guests {
        value.push_str(" guests");
    }
    Ok(value)
}

/// Someone else in the room, as LiveKit has them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerPerson {
    pub identity: String,
    pub name: String,
    pub joined_at: i64,
}

pub(crate) struct Server {
    pub(crate) bot: String,
    stage: Stage,
    me: Option<(String, i64)>,
    pub(crate) people: Vec<ServerPerson>,
    speaking: Vec<String>,
    may_talk: bool,
    key: Option<RoomKey>,
    asking: Option<Asking>,
    /// Identity keys met in key exchanges, by folded nick.
    keys: Vec<(String, Vec<u8>, CallTrust)>,
    /// Asks that came before this end had the key or saw the asker in the
    /// LiveKit room: their folded nick, their nick, the line's value, and
    /// until when.
    held: Vec<(String, String, String, Instant)>,
}

enum Stage {
    Token { until: Instant },
    Media,
}

struct RoomKey {
    bytes: Vec<u8>,
    ours: bool,
}

struct Asking {
    nick: String,
    private: EphemeralPrivateKey,
    public: Vec<u8>,
    until: Instant,
    tried: Vec<String>,
}

impl Server {
    pub(crate) fn new(bot: String) -> Self {
        Server {
            bot,
            stage: Stage::Token {
                until: Instant::now() + TOKEN_WITHIN,
            },
            me: None,
            people: Vec::new(),
            speaking: Vec::new(),
            may_talk: true,
            key: None,
            asking: None,
            keys: Vec::new(),
            held: Vec::new(),
        }
    }
}

impl SessionState {
    /// Asks the room bot for a token to the room in `channel`.
    pub(crate) fn ask_for_token(&mut self, bot: &str, channel: &str) {
        self.send_room_tag(bot, ROOM_TAG, format!("token {channel}"));
    }

    /// The people of the joined LiveKit room, for the window.
    pub(crate) fn server_people(&self, server: &Server) -> Vec<RoomPerson> {
        server
            .people
            .iter()
            .map(|person| {
                let folded = self.fold(&person.name);
                let met = server.keys.iter().find(|(f, _, _)| *f == folded);
                RoomPerson {
                    nick: person.name.clone(),
                    link: RoomLink::Connected,
                    speaking: server.speaking.contains(&person.identity),
                    video: Some(person.identity.clone()),
                    trust: met.map(|(_, _, trust)| *trust),
                    code: met.and_then(|(_, key, _)| self.code_with(key)),
                    guest: person.identity.starts_with("guest:"),
                }
            })
            .collect()
    }

    pub(crate) fn server_state(&self, server: &Server) -> ircx_ipc::ServerRoom {
        let stage = match (&server.stage, &server.me, &server.key) {
            (Stage::Token { .. }, _, _) => ServerStage::AskingBot,
            (Stage::Media, None, _) => ServerStage::Connecting,
            (Stage::Media, Some(_), None) => ServerStage::WaitingForKey,
            (Stage::Media, Some(_), Some(_)) => ServerStage::Encrypted,
        };
        ircx_ipc::ServerRoom {
            stage,
            may_talk: server.may_talk,
            guest: server.me.as_ref().is_some_and(|(me, _)| me.starts_with("guest:")),
        }
    }

    /// A room-tag or room-key line from someone, already past ignore.
    /// `false` if it was not one.
    pub(crate) fn server_room_line(&mut self, message: &Message, sender: &Sender) -> bool {
        let ours = message.tag(ROOM_TAG).is_some() || message.tag(ROOMKEY_TAG).is_some();
        if ours && self.is_me(&sender.nick) {
            return true;
        }
        if let Some(value) = message.tag(ROOM_TAG) {
            let value = value.to_string();
            self.bot_answered(sender, &value);
            return true;
        }
        if let Some(value) = message.tag(ROOMKEY_TAG) {
            let value = value.to_string();
            self.room_key_line(sender, &value);
            return true;
        }
        false
    }

    fn bot_answered(&mut self, sender: &Sender, value: &str) {
        let mut words = value.split(' ');
        let (Some(op), Some(channel)) = (words.next(), words.next()) else {
            return;
        };
        let Some(room) = self.room.as_ref() else {
            return;
        };
        let Some(server) = room.server.as_ref() else {
            return;
        };
        let asked = matches!(server.stage, Stage::Token { .. })
            && self.fold(&sender.nick) == self.fold(&server.bot)
            && self.fold(channel) == room.key;
        if !asked {
            return;
        }
        let (id, name) = (room.id.clone(), room.channel.clone());
        match (op, words.next(), words.next()) {
            ("grant", Some(url), Some(token)) => {
                let mut placeholder = vec![0; KEY_LEN];
                if SystemRandom::new().fill(&mut placeholder).is_err() {
                    self.leave_room(Some(format!("Left the voice room in {name}: no randomness")));
                    return;
                }
                if let Some(server) = self.room.as_mut().and_then(|r| r.server.as_mut()) {
                    server.stage = Stage::Media;
                }
                self.actions.push(Action::OpenServerRoom {
                    room: id,
                    channel: name,
                    url: url.to_string(),
                    token: token.to_string(),
                    placeholder,
                });
                self.refresh_voice_rooms();
            }
            ("deny", reason, _) => {
                let why = match reason.unwrap_or_default() {
                    "not-member" => "you are not in the channel",
                    "no-account" => "it needs an account, and you are not logged in",
                    "no-room" => "the room bot does not serve it",
                    "rate" => "too many tries; wait a moment",
                    _ => "its server is not answering",
                };
                self.leave_room(Some(format!("Could not join the voice room in {name}: {why}")));
            }
            _ => {}
        }
    }

    /// LiveKit took this end in.
    pub fn room_server_joined(&mut self, identity: &str, joined_at: i64) -> Vec<Action> {
        if let Some(server) = self.server_mut() {
            server.me = Some((identity.to_string(), joined_at));
        }
        self.settle_key();
        self.drain_rooms()
    }

    pub fn room_people(&mut self, people: Vec<ServerPerson>) -> Vec<Action> {
        if let Some(server) = self.server_mut() {
            server.people = people;
        }
        self.settle_key();
        self.answer_held();
        self.drain_rooms()
    }

    pub fn room_may_talk(&mut self, may: bool) -> Vec<Action> {
        let Some(server) = self.server_mut() else {
            return self.drain_rooms();
        };
        if server.may_talk == may {
            return self.drain_rooms();
        }
        server.may_talk = may;
        self.refresh_voice_rooms();
        let channel = self.room.as_ref().map(|r| r.channel.clone()).unwrap_or_default();
        let note = match may {
            true => format!("You can talk in the voice room in {channel} again"),
            false => format!(
                "You can listen in the voice room in {channel}, but only voiced people can talk there now"
            ),
        };
        self.room_note(&note)
    }

    pub(crate) fn server_speaking(&mut self, identities: &[String]) {
        if let Some(server) = self.server_mut() {
            server.speaking = identities.to_vec();
        }
    }

    pub(crate) fn expire_server(&mut self, now: Instant) {
        let Some(server) = self.server_mut() else {
            return;
        };
        if matches!(server.stage, Stage::Token { until } if until <= now) {
            let channel = self.room.as_ref().map(|r| r.channel.clone()).unwrap_or_default();
            self.leave_room(Some(format!(
                "Could not join the voice room in {channel}: its server is not answering"
            )));
            return;
        }
        if server.asking.as_ref().is_some_and(|a| a.until <= now) {
            self.settle_key();
        }
    }

    fn server_mut(&mut self) -> Option<&mut Server> {
        self.room.as_mut()?.server.as_mut()
    }

    fn drain_rooms(&mut self) -> Vec<Action> {
        self.refresh_voice_rooms();
        self.drain()
    }

    /// Makes a key, asks for one, or waits, as section 6.1 of the spec says.
    fn settle_key(&mut self) {
        let now = Instant::now();
        let Some(room) = self.room.as_ref() else {
            return;
        };
        let (id, channel) = (room.id.clone(), room.channel.clone());
        let Some(server) = room.server.as_ref() else {
            return;
        };
        let Some((my_identity, my_join)) = server.me.clone() else {
            return;
        };
        if server.asking.as_ref().is_some_and(|a| a.until > now) {
            return;
        }
        let tried = server.asking.as_ref().map(|a| a.tried.clone()).unwrap_or_default();
        let me = (my_join, my_identity.as_str());
        let holds_own = server.key.as_ref().is_some_and(|k| k.ours);
        let candidate = server
            .people
            .iter()
            .filter(|p| tried.iter().filter(|t| **t == p.identity).count() < ASKS_EACH)
            .filter(|p| !holds_own || (p.joined_at, p.identity.as_str()) < me)
            .find(|p| !p.identity.starts_with("guest:"))
            .cloned();
        let has_key = server.key.is_some();
        let target = candidate.and_then(|p| {
            let present = self
                .channels
                .get(&self.fold(&channel))
                .is_some_and(|c| c.members.contains_key(&self.fold(&p.name)));
            present.then_some(p)
        });
        match target {
            Some(person) if !(has_key && !holds_own) => self.ask_for_key(&channel, person, tried),
            _ => {
                if let Some(server) = self.server_mut() {
                    server.asking = None;
                }
                if !has_key {
                    self.make_key(&id);
                }
            }
        }
    }

    fn make_key(&mut self, room: &str) {
        let mut bytes = vec![0; KEY_LEN];
        if SystemRandom::new().fill(&mut bytes).is_err() {
            return;
        }
        if let Some(server) = self.server_mut() {
            server.key = Some(RoomKey {
                bytes: bytes.clone(),
                ours: true,
            });
        }
        self.actions.push(Action::RoomKey {
            room: room.to_string(),
            key: bytes,
        });
        self.answer_held();
    }

    fn ask_for_key(&mut self, channel: &str, person: ServerPerson, mut tried: Vec<String>) {
        let Some(own) = self.identity.clone() else {
            return;
        };
        let rng = SystemRandom::new();
        let Ok(private) = EphemeralPrivateKey::generate(&X25519, &rng) else {
            return;
        };
        let Ok(public) = private.compute_public_key() else {
            return;
        };
        let public = public.as_ref().to_vec();
        let idpub = b64(&own.public());
        let eph = b64(&public);
        let me = self.nick.clone();
        let signed = signed_text("ask", channel, &me, &person.name, &idpub, &eph, None);
        let sig = b64(&own.sign(signed.as_bytes()));
        self.send_room_tag(&person.name, ROOMKEY_TAG, format!("ask {channel} {idpub} {eph} {sig}"));
        tried.push(person.identity);
        if let Some(server) = self.server_mut() {
            server.asking = Some(Asking {
                nick: person.name,
                private,
                public,
                until: Instant::now() + KEY_WITHIN,
                tried,
            });
        }
    }

    fn room_key_line(&mut self, sender: &Sender, value: &str) {
        let words: Vec<&str> = value.split(' ').collect();
        match words.as_slice() {
            ["ask", channel, idpub, eph, sig] => {
                if !self.answer_ask(sender, channel, idpub, eph, sig) {
                    self.hold(sender, value);
                }
            }
            ["key", channel, idpub, eph, sealed, sig] => {
                self.take_key(sender, channel, idpub, eph, sealed, sig)
            }
            _ => {}
        }
    }

    /// Answers an ask. `false` if it may be answerable later: the asker is
    /// in the channel, but this end has no key yet or LiveKit has not shown
    /// them in the room.
    fn answer_ask(&mut self, sender: &Sender, channel: &str, idpub: &str, eph: &str, sig: &str) -> bool {
        let Some(room) = self.room.as_ref() else {
            return true;
        };
        if self.fold(channel) != room.key {
            return true;
        }
        let Some(server) = room.server.as_ref() else {
            return true;
        };
        let folded = self.fold(&sender.nick);
        let in_channel = self
            .channels
            .get(&room.key)
            .is_some_and(|c| c.members.contains_key(&folded));
        if !in_channel {
            return true;
        }
        if server.me.as_ref().is_some_and(|(me, _)| me.starts_with("guest:")) {
            return true;
        }
        let Some(key) = server.key.as_ref().map(|k| k.bytes.clone()) else {
            return false;
        };
        let expected = self
            .known_account(&sender.nick)
            .unwrap_or_else(|| format!("guest:{}", sender.nick));
        let in_livekit = server
            .people
            .iter()
            .any(|p| self.fold(&p.name) == folded && p.identity.eq_ignore_ascii_case(&expected));
        if !in_livekit {
            return false;
        }
        let me = self.nick.clone();
        let signed = signed_text("ask", channel, &sender.nick, &me, idpub, eph, None);
        let Some(their_key) = self.check_signed(&sender.nick, idpub, &signed, sig) else {
            return true;
        };
        let Some(own) = self.identity.clone() else {
            return true;
        };
        let Some(their_eph) = unb64(eph) else {
            return true;
        };
        let rng = SystemRandom::new();
        let Ok(private) = EphemeralPrivateKey::generate(&X25519, &rng) else {
            return true;
        };
        let Ok(public) = private.compute_public_key() else {
            return true;
        };
        let salt = [their_eph.as_slice(), public.as_ref()].concat();
        let Some(sealed) = agree(private, &their_eph, &salt, channel, |k| seal(k, &key)) else {
            return true;
        };
        let (idpub_own, eph_own, sealed) = (b64(&own.public()), b64(public.as_ref()), b64(&sealed));
        let signed = signed_text("key", channel, &me, &sender.nick, &idpub_own, &eph_own, Some(&sealed));
        let sig = b64(&own.sign(signed.as_bytes()));
        self.remember_met(&sender.nick, their_key);
        self.send_room_tag(
            &sender.nick,
            ROOMKEY_TAG,
            format!("key {channel} {idpub_own} {eph_own} {sealed} {sig}"),
        );
        true
    }

    fn hold(&mut self, sender: &Sender, value: &str) {
        let folded = self.fold(&sender.nick);
        let until = Instant::now() + KEY_WITHIN;
        let nick = sender.nick.clone();
        if let Some(server) = self.server_mut() {
            server.held.retain(|(f, _, _, _)| *f != folded);
            server.held.push((folded, nick, value.to_string(), until));
        }
    }

    fn take_key(&mut self, sender: &Sender, channel: &str, idpub: &str, eph: &str, sealed: &str, sig: &str) {
        let folded = self.fold(&sender.nick);
        let Some(room) = self.room.as_ref() else {
            return;
        };
        if self.fold(channel) != room.key {
            return;
        }
        let id = room.id.clone();
        let asked = room
            .server
            .as_ref()
            .and_then(|s| s.asking.as_ref())
            .is_some_and(|a| self.fold(&a.nick) == folded);
        if !asked {
            return;
        }
        let me = self.nick.clone();
        let signed = signed_text("key", channel, &sender.nick, &me, idpub, eph, Some(sealed));
        let Some(their_key) = self.check_signed(&sender.nick, idpub, &signed, sig) else {
            self.settle_key_after_refusal();
            return;
        };
        let (Some(their_eph), Some(sealed)) = (unb64(eph), unb64(sealed)) else {
            return;
        };
        let Some(asking) = self.server_mut().and_then(|s| s.asking.take()) else {
            return;
        };
        let salt = [asking.public.as_slice(), their_eph.as_slice()].concat();
        let opened = agree(asking.private, &their_eph, &salt, channel, |k| open(k, &sealed));
        let Some(key) = opened.filter(|k| k.len() == KEY_LEN) else {
            return;
        };
        self.remember_met(&sender.nick, their_key);
        if let Some(server) = self.server_mut() {
            server.key = Some(RoomKey {
                bytes: key.clone(),
                ours: false,
            });
        }
        self.actions.push(Action::RoomKey { room: id, key });
        self.answer_held();
        self.refresh_voice_rooms();
    }

    fn answer_held(&mut self) {
        let now = Instant::now();
        let held = self.server_mut().map(|s| std::mem::take(&mut s.held)).unwrap_or_default();
        for (_, nick, value, until) in held {
            if until > now {
                let sender = Sender {
                    nick,
                    user: None,
                    host: None,
                    account: None,
                    is_self: false,
                };
                self.room_key_line(&sender, &value);
            }
        }
    }

    fn settle_key_after_refusal(&mut self) {
        if let Some(asking) = self.server_mut().and_then(|s| s.asking.as_mut()) {
            asking.until = Instant::now();
        }
        self.settle_key();
    }

    /// The sender's identity key, if the signature holds and the key is not
    /// a changed one for somebody verified.
    fn check_signed(&mut self, nick: &str, idpub: &str, signed: &str, sig: &str) -> Option<Vec<u8>> {
        let key = unb64(idpub)?;
        let sig = unb64(sig)?;
        if !identity::verify(&key, signed.as_bytes(), &sig) {
            return None;
        }
        let folded = self.fold(nick);
        let trust = identity::trust(self.call_keys.get(&folded), &key);
        if trust == CallTrust::KeyChanged {
            if let Some(server) = self.server_mut() {
                server.keys.retain(|(f, _, _)| *f != folded);
                server.keys.push((folded, key, CallTrust::KeyChanged));
            }
            let channel = self.room.as_ref().map(|r| r.channel.clone()).unwrap_or_default();
            let note = format!("{nick}'s identity key changed, so the voice room in {channel} did not trust it");
            if let Some(room) = &self.room {
                let target = self.canonical(&room.channel);
                let line = self.local_message(&target, MessageKind::Client, note);
                self.append(line);
            }
            return None;
        }
        if self.call_keys.get(&folded).is_none_or(|known| known.key != key) {
            self.call_keys.insert(
                folded,
                KnownKey {
                    key: key.clone(),
                    verified: false,
                },
            );
            self.actions.push(Action::RememberCallKey {
                nick: nick.to_string(),
                key: key.clone(),
            });
        }
        Some(key)
    }

    fn remember_met(&mut self, nick: &str, key: Vec<u8>) {
        let folded = self.fold(nick);
        let trust = identity::trust(self.call_keys.get(&folded), &key);
        if let Some(server) = self.server_mut() {
            server.keys.retain(|(f, _, _)| *f != folded);
            server.keys.push((folded, key, trust));
        }
    }

    /// Weighs the keys met in the room again, after one was verified.
    pub(crate) fn retrust_server(&mut self) {
        let known: Vec<(String, CallTrust)> = self
            .room
            .as_ref()
            .and_then(|r| r.server.as_ref())
            .map(|s| {
                s.keys
                    .iter()
                    .map(|(f, k, _)| (f.clone(), identity::trust(self.call_keys.get(f), k)))
                    .collect()
            })
            .unwrap_or_default();
        if let Some(server) = self.server_mut() {
            for (folded, trust) in known {
                if let Some(entry) = server.keys.iter_mut().find(|(f, _, _)| *f == folded) {
                    entry.2 = trust;
                }
            }
        }
    }

    pub(crate) fn server_key_of(&self, folded: &str) -> Option<Vec<u8>> {
        let server = self.room.as_ref()?.server.as_ref()?;
        server
            .keys
            .iter()
            .find(|(f, _, _)| f == folded)
            .map(|(_, k, _)| k.clone())
    }

    fn send_room_tag(&mut self, nick: &str, tag: &str, value: String) {
        if !self.registered {
            return;
        }
        if let Ok(line) = MessageBuilder::new("TAGMSG")
            .tag(tag, Some(value))
            .param(nick)
            .build()
        {
            self.send_line(line.to_line());
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn signed_text(
    op: &str,
    channel: &str,
    sender: &str,
    recipient: &str,
    idpub: &str,
    eph: &str,
    sealed: Option<&str>,
) -> String {
    let mut lines = vec![
        CONTEXT.to_string(),
        op.to_string(),
        channel.to_ascii_lowercase(),
        sender.to_ascii_lowercase(),
        recipient.to_ascii_lowercase(),
        idpub.to_string(),
        eph.to_string(),
    ];
    if let Some(sealed) = sealed {
        lines.push(sealed.to_string());
    }
    lines.join("\n")
}

fn agree<R>(
    private: EphemeralPrivateKey,
    their_public: &[u8],
    salt: &[u8],
    channel: &str,
    with: impl FnOnce(aead::LessSafeKey) -> Option<R>,
) -> Option<R> {
    let info = format!("{CONTEXT} {}", channel.to_ascii_lowercase());
    let peer = UnparsedPublicKey::new(&X25519, their_public);
    agreement::agree_ephemeral(private, &peer, |secret| {
        let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, salt).extract(secret);
        let info = [info.as_bytes()];
        let okm = prk.expand(&info, &aead::CHACHA20_POLY1305).ok()?;
        let key = aead::UnboundKey::from(okm);
        with(aead::LessSafeKey::new(key))
    })
    .ok()
    .flatten()
}

fn seal(key: aead::LessSafeKey, room_key: &[u8]) -> Option<Vec<u8>> {
    let mut sealed = room_key.to_vec();
    let nonce = aead::Nonce::assume_unique_for_key([0; 12]);
    key.seal_in_place_append_tag(nonce, aead::Aad::empty(), &mut sealed)
        .ok()?;
    Some(sealed)
}

fn open(key: aead::LessSafeKey, sealed: &[u8]) -> Option<Vec<u8>> {
    let mut buffer = sealed.to_vec();
    let nonce = aead::Nonce::assume_unique_for_key([0; 12]);
    let plain = key.open_in_place(nonce, aead::Aad::empty(), &mut buffer).ok()?;
    Some(plain.to_vec())
}

fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

fn unb64(text: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(text).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_op_writes_what_the_voice_key_reads() {
        let server = ircx_ipc::RoomServer {
            url: " wss://lk.example ".into(),
            bot: Some("rooms2".into()),
            guests: true,
        };
        let value = voice_value(&server).unwrap();
        assert_eq!(value, "livekit=wss://lk.example bot=rooms2 guests");
        assert_eq!(
            VoiceSetting::parse(&value),
            VoiceSetting {
                livekit: Some("wss://lk.example".into()),
                bot: Some("rooms2".into()),
                guests: true,
            }
        );
        let plain = ircx_ipc::RoomServer {
            url: "ws://127.0.0.1:7880".into(),
            bot: Some(" ".into()),
            guests: false,
        };
        assert_eq!(voice_value(&plain).unwrap(), "livekit=ws://127.0.0.1:7880");
        for url in ["https://lk.example", "wss://", "wss://a b"] {
            let bad = ircx_ipc::RoomServer { url: url.into(), ..plain.clone() };
            assert!(voice_value(&bad).is_err(), "{url}");
        }
    }

    #[test]
    fn the_voice_key_reads_its_words() {
        let s = VoiceSetting::parse("livekit=wss://lk.example:7880 bot=rooms guests");
        assert_eq!(s.livekit.as_deref(), Some("wss://lk.example:7880"));
        assert_eq!(s.bot.as_deref(), Some("rooms"));
        assert!(s.guests);
        assert_eq!(VoiceSetting::parse("1"), VoiceSetting::default());
    }

    #[test]
    fn a_sealed_key_opens_only_for_the_one_who_asked() {
        let rng = SystemRandom::new();
        let asker = EphemeralPrivateKey::generate(&X25519, &rng).unwrap();
        let asker_pub = asker.compute_public_key().unwrap().as_ref().to_vec();
        let member = EphemeralPrivateKey::generate(&X25519, &rng).unwrap();
        let member_pub = member.compute_public_key().unwrap().as_ref().to_vec();
        let salt = [asker_pub.as_slice(), member_pub.as_slice()].concat();
        let room_key = [7u8; KEY_LEN];
        let sealed = agree(member, &asker_pub, &salt, "#Voice", |k| seal(k, &room_key)).unwrap();
        assert_eq!(sealed.len(), KEY_LEN + 16);

        let stranger = EphemeralPrivateKey::generate(&X25519, &rng).unwrap();
        assert!(agree(stranger, &member_pub, &salt, "#voice", |k| open(k, &sealed)).is_none());
        let opened = agree(asker, &member_pub, &salt, "#voice", |k| open(k, &sealed)).unwrap();
        assert_eq!(opened, room_key);
    }

    #[test]
    fn the_signed_text_is_the_specs() {
        let text = signed_text("ask", "#Voice", "Dave", "erin", "ID", "EPH", None);
        assert_eq!(text, "room-key-v1\nask\n#voice\ndave\nerin\nID\nEPH");
        let text = signed_text("key", "#v", "a", "b", "I", "E", Some("BOX"));
        assert!(text.ends_with("\nI\nE\nBOX"));
    }

    mod sessions {
        use std::sync::Arc;

        use super::super::*;
        use crate::call::VOICE_KEY;
        use crate::calls::tests::{identity_of, session};

        fn as_nick(nick: &str) -> SessionState {
            let mut session = session();
            session.nick = nick.to_string();
            session.set_call_identity(Arc::new(identity_of(nick)), Vec::new());
            session.caps.record_available("draft/metadata-2 extended-join");
            session.caps.ack("draft/metadata-2 extended-join");
            session.on_line(&format!(":{nick}!u@h JOIN #dev {nick} :{nick}"));
            for other in ["alice", "bob", "mallory"] {
                if other != nick {
                    session.on_line(&format!(":{other}!u@h JOIN #dev {other} :{other}"));
                }
            }
            session.on_line(&format!(
                ":ergo.test 761 * #dev {VOICE_KEY} * :livekit=ws://lk bot=rooms"
            ));
            session
        }

        fn sent(actions: &[Action]) -> Vec<String> {
            actions
                .iter()
                .filter_map(|a| match a {
                    Action::Send { line, .. } => Some(line.clone()),
                    _ => None,
                })
                .collect()
        }

        fn key_of(actions: &[Action]) -> Option<Vec<u8>> {
            actions.iter().find_map(|a| match a {
                Action::RoomKey { key, .. } => Some(key.clone()),
                _ => None,
            })
        }

        /// A TAGMSG this end sent to `to`, as `to` receives it from `from`.
        fn relay(lines: &[String], from: &str, to: &str) -> String {
            let line = lines
                .iter()
                .find(|l| l.contains("roomkey") && l.ends_with(&format!("TAGMSG {to}")))
                .expect("a room key line");
            line.replacen(" TAGMSG", &format!(" :{from}!u@h TAGMSG"), 1)
        }

        fn granted(session: &mut SessionState) -> Vec<Action> {
            session.join_voice_room("#dev").0.unwrap();
            session.on_line(&format!(
                "@{ROOM_TAG}=grant\\s#dev\\sws://lk\\sJWT :rooms!b@h TAGMSG {}",
                session.nick
            ))
        }

        #[test]
        fn joining_asks_the_bot_and_a_grant_opens_the_room() {
            let mut alice = as_nick("alice");
            let (joined, actions) = alice.join_voice_room("#dev");
            joined.unwrap();
            assert!(sent(&actions)
                .iter()
                .any(|l| l == &format!("@{ROOM_TAG}=token\\s#dev TAGMSG rooms")));
            let fake = alice.on_line(&format!("@{ROOM_TAG}=grant\\s#dev\\sws://x\\sJWT :bob!u@h TAGMSG alice"));
            assert!(!fake.iter().any(|a| matches!(a, Action::OpenServerRoom { .. })));
            let actions = alice.on_line(&format!(
                "@{ROOM_TAG}=grant\\s#dev\\sws://lk\\sJWT :rooms!b@h TAGMSG alice"
            ));
            let opened = actions.iter().find_map(|a| match a {
                Action::OpenServerRoom { url, token, placeholder, .. } => {
                    Some((url.clone(), token.clone(), placeholder.len()))
                }
                _ => None,
            });
            assert_eq!(opened, Some(("ws://lk".into(), "JWT".into(), KEY_LEN)));
        }

        fn stage(session: &SessionState) -> Option<ServerStage> {
            let rooms = session.voice_rooms();
            rooms[0].server.as_ref().map(|server| server.stage)
        }

        #[test]
        fn the_room_shows_how_far_joining_has_got() {
            let mut bob = as_nick("bob");
            bob.join_voice_room("#dev").0.unwrap();
            assert_eq!(stage(&bob), Some(ServerStage::AskingBot));
            granted_again(&mut bob);
            assert_eq!(stage(&bob), Some(ServerStage::Connecting));
            bob.room_server_joined("bob", 200);
            bob.room_people(vec![ServerPerson {
                identity: "guest:alice".into(),
                name: "alice".into(),
                joined_at: 100,
            }]);
            assert_eq!(stage(&bob), Some(ServerStage::Encrypted));
            assert!(bob.voice_rooms()[0].people[0].guest);
            bob.room_may_talk(false);
            assert!(!bob.voice_rooms()[0].server.as_ref().unwrap().may_talk);
        }

        #[test]
        fn a_member_already_there_leaves_the_newcomer_waiting_for_the_key() {
            let mut bob = as_nick("bob");
            granted(&mut bob);
            bob.room_people(vec![ServerPerson {
                identity: "alice".into(),
                name: "alice".into(),
                joined_at: 100,
            }]);
            bob.room_server_joined("bob", 200);
            assert_eq!(stage(&bob), Some(ServerStage::WaitingForKey));
        }

        fn granted_again(session: &mut SessionState) {
            session.on_line(&format!(
                "@{ROOM_TAG}=grant\\s#dev\\sws://lk\\sJWT :rooms!b@h TAGMSG {}",
                session.nick
            ));
        }

        #[test]
        fn a_deny_leaves_with_the_reason() {
            let mut alice = as_nick("alice");
            alice.join_voice_room("#dev").0.unwrap();
            alice.on_line(&format!("@{ROOM_TAG}=deny\\s#dev\\sno-account :rooms!b@h TAGMSG alice"));
            assert!(alice.room.is_none());
        }

        #[test]
        fn the_first_in_makes_the_key_and_the_next_gets_it_sealed() {
            let mut alice = as_nick("alice");
            granted(&mut alice);
            let actions = alice.room_server_joined("alice", 100);
            let key = key_of(&actions).expect("alice makes a key");
            assert!(key_of(&alice.room_people(Vec::new())).is_none());

            let mut bob = as_nick("bob");
            granted(&mut bob);
            let alice_there = ServerPerson {
                identity: "alice".into(),
                name: "alice".into(),
                joined_at: 100,
            };
            bob.room_people(vec![alice_there]);
            let asked = bob.room_server_joined("bob", 200);
            assert!(key_of(&asked).is_none());
            let ask = relay(&sent(&asked), "bob", "alice");

            let bob_there = ServerPerson {
                identity: "bob".into(),
                name: "bob".into(),
                joined_at: 200,
            };
            alice.room_people(vec![bob_there]);
            let answered = alice.on_line(&ask);
            let reply = relay(&sent(&answered), "alice", "bob");

            let mut mallory = as_nick("mallory");
            granted(&mut mallory);
            mallory.room_server_joined("mallory", 300);
            assert!(key_of(&mallory.on_line(&reply.replace("TAGMSG bob", "TAGMSG mallory"))).is_none());

            let taken = bob.on_line(&reply);
            assert_eq!(key_of(&taken), Some(key));
        }

        #[test]
        fn an_ask_waits_until_livekit_shows_the_asker() {
            let mut alice = as_nick("alice");
            granted(&mut alice);
            alice.room_server_joined("alice", 100);
            alice.room_people(Vec::new());

            let mut bob = as_nick("bob");
            granted(&mut bob);
            let alice_there = ServerPerson {
                identity: "alice".into(),
                name: "alice".into(),
                joined_at: 100,
            };
            bob.room_people(vec![alice_there]);
            let ask = relay(&sent(&bob.room_server_joined("bob", 200)), "bob", "alice");
            assert!(sent(&alice.on_line(&ask)).is_empty());

            let bob_there = ServerPerson {
                identity: "bob".into(),
                name: "bob".into(),
                joined_at: 200,
            };
            let reply = relay(&sent(&alice.room_people(vec![bob_there])), "alice", "bob");
            assert!(key_of(&bob.on_line(&reply)).is_some());
        }

        #[test]
        fn a_tampered_ask_is_not_answered() {
            let mut alice = as_nick("alice");
            granted(&mut alice);
            alice.room_server_joined("alice", 100);
            alice.room_people(Vec::new());
            let mut bob = as_nick("bob");
            granted(&mut bob);
            let alice_there = ServerPerson {
                identity: "alice".into(),
                name: "alice".into(),
                joined_at: 100,
            };
            bob.room_people(vec![alice_there]);
            let ask = relay(&sent(&bob.room_server_joined("bob", 200)), "bob", "alice");
            alice.room_people(vec![ServerPerson {
                identity: "mallory".into(),
                name: "mallory".into(),
                joined_at: 200,
            }]);
            let as_mallory = ask.replace(":bob!u@h", ":mallory!u@h");
            assert!(sent(&alice.on_line(&as_mallory)).is_empty());
        }
    }
}
