use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Instant;

use ircx_ipc::{
    Channel, ChannelListing, ChatMessage, ConnectionStatus, Delivery, IrcxEvent, Member,
    MessageKind, MessageSource, Network, NetworkConfig, NetworkId, Query, SaslMechanism,
    SaslStatus, Sender, Severity, TargetName, Topic,
};
use ircx_net::TlsInfo;
use ircx_proto::{Command, Message, MessageBuilder, Prefix};
use ircx_store::OpenTarget;
use time::OffsetDateTime;
use tracing::debug;

#[cfg(feature = "calls")]
use crate::calls::CallRecord;
use crate::caps::Caps;
use crate::casemap::CaseMapping;
use crate::client;
use crate::history;
use crate::isupport::ISupport;
use crate::numeric::{self, *};
use crate::sasl;
use crate::scram;
use crate::sts;
use crate::text;
#[cfg(feature = "dcc")]
use crate::transfers::{TransferJob, TransferRecord};
use crate::who;
use base64::engine::general_purpose::STANDARD;
use base64::Engine;

mod chathistory;
mod members;
mod messages;
mod metadata;
mod modes;
mod negotiation;
mod outgoing;
mod presence;
mod replies;
mod views;

/// The network's own tab: connection notes, MOTD, WHOIS output, anything the
/// server said that was not about a channel.
pub const SERVER_TARGET: &str = "*";

/// How many channels a `LIST` may leave in memory.
const MAX_LISTING: usize = 50_000;

/// Who decided this client is away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AwaySource {
    /// `/away`, typed by the reader.
    Reader,
    /// The idle timer.
    Idle,
}

#[derive(Debug)]
pub enum Action {
    /// `ticket` is what the transport reports back once the line is written.
    Send {
        line: String,
        ticket: u64,
    },
    /// Boxed so an action is the size of a line, not of the largest event.
    Emit(Box<IrcxEvent>),
    /// The user is in this conversation.
    Remember(OpenTarget),
    /// The user left this conversation or closed it; drop it from that set.
    Forget(TargetName),
    /// The answer to one reader's `page_back` arrived.
    PagedBack {
        label: String,
        more: bool,
    },
    StsPolicy {
        host: String,
        port: Option<u16>,
        duration: u64,
    },
    StsUpgrade {
        port: u16,
    },
    /// The connection is still open as far as the socket knows and is not
    /// carrying anything.
    Stalled {
        reason: String,
    },
    /// Remember the key a channel is joined with, or forget it.
    ChannelKey {
        channel: String,
        key: Option<String>,
    },
    /// Write an ignore down, or take it away.
    Ignore {
        nick: String,
        ignored: bool,
    },
    Watch {
        nick: String,
        watched: bool,
    },
    /// The real name the server accepted.
    Realname {
        text: String,
    },
    /// Open the connection this transfer needs and move the file.
    #[cfg(feature = "dcc")]
    RunTransfer(Box<TransferJob>),
    /// Stop a transfer's task wherever it got to.
    #[cfg(feature = "dcc")]
    StopTransfer {
        id: String,
    },
    /// A resume this client agreed to, for a job already waiting to send.
    #[cfg(feature = "dcc")]
    ResumeTransferAt {
        id: String,
        from: u64,
    },
    /// A key somebody presented, for the store to keep.
    #[cfg(feature = "calls")]
    RememberCallKey {
        nick: String,
        key: Vec<u8>,
    },
    /// A key the reader compared a code for, for the store to keep as verified.
    #[cfg(feature = "calls")]
    VerifyCallKey {
        nick: String,
        key: Vec<u8>,
    },
    /// Make this end of a call's connection and gather its handshake, which
    /// comes back through `call_handshake`. With `remote`, the other end has
    /// already given its own and the connection can start at once.
    #[cfg(feature = "calls")]
    PrepareCall {
        id: String,
        /// Whether the call carries pictures at all.
        video: bool,
        /// Whether this side's camera starts on.
        camera: bool,
        remote: Option<String>,
    },
    /// The other end's handshake, for a call already prepared.
    #[cfg(feature = "calls")]
    ConnectCall {
        id: String,
        remote: String,
    },
    /// Stop or restart a connected call's media.
    #[cfg(feature = "calls")]
    HoldCall {
        id: String,
        held: bool,
    },
    /// Tear a call's connection down, wherever it got to.
    #[cfg(feature = "calls")]
    EndCall {
        id: String,
    },
    #[cfg(feature = "calls")]
    MuteCall {
        id: String,
        muted: bool,
    },
    #[cfg(feature = "calls")]
    CameraCall {
        id: String,
        on: bool,
    },
    /// Open the sound devices for a voice room, with no links yet.
    #[cfg(feature = "calls")]
    OpenRoom {
        room: String,
        /// What the room's pictures go by for the window.
        channel: String,
    },
    /// Turn the camera on or off in the room.
    #[cfg(feature = "calls")]
    RoomCamera {
        room: String,
        on: bool,
    },
    /// Make one link in a room and gather its handshake, which comes back
    /// through `room_handshake`. With `remote`, the other end offered.
    #[cfg(feature = "calls")]
    RoomPeer {
        room: String,
        link: String,
        remote: Option<String>,
    },
    /// The other end's answer to this end's offer on one link.
    #[cfg(feature = "calls")]
    RoomPeerAnswer {
        room: String,
        link: String,
        remote: String,
    },
    #[cfg(feature = "calls")]
    RoomPeerGone {
        room: String,
        link: String,
    },
    #[cfg(feature = "calls")]
    MuteRoom {
        room: String,
        muted: bool,
    },
    #[cfg(feature = "calls")]
    DeafenRoom {
        room: String,
        deafened: bool,
    },
    #[cfg(feature = "calls")]
    CloseRoom {
        room: String,
    },
    /// Close the connection and stop retrying.
    Close,
}

/// A conversation that was open when the app last ran, and where its record
/// left off.
#[derive(Debug, Clone)]
pub struct Restored {
    pub target: OpenTarget,
    pub newest: Option<String>,
    /// The key this channel was last joined with, where the keyring still has
    /// one.
    pub key: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SaslCredentials {
    pub mechanism: SaslMechanism,
    pub account: String,
    pub password: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SessionConfig {
    pub network: NetworkId,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub tls: bool,
    pub tls_verify: bool,
    pub socks5_proxy: Option<String>,
    /// The PEM this network presents, if SASL EXTERNAL is to have anything to
    /// authenticate with.
    pub client_certificate: Option<String>,
    pub nick: String,
    pub alt_nicks: Vec<String>,
    pub username: String,
    pub realname: String,
    pub sasl: Option<SaslCredentials>,
    pub connect_commands: Vec<String>,
    pub autojoin: Vec<String>,
    /// What is said on the way out when nothing else is.
    pub quit_message: Option<String>,
    pub part_message: Option<String>,
    pub away_message: Option<String>,
}

impl SessionConfig {
    /// `password` comes from the keyring, which `NetworkConfig` deliberately
    /// cannot carry back out of the store.
    pub fn from_network(
        network: NetworkId,
        config: &NetworkConfig,
        password: Option<String>,
    ) -> Self {
        Self {
            network,
            name: config.name.clone(),
            host: config.host.clone(),
            port: config.port,
            tls: config.tls,
            tls_verify: config.tls_verify,
            socks5_proxy: config.socks5_proxy.clone(),
            client_certificate: config.client_certificate.clone(),
            nick: config.nick.clone(),
            alt_nicks: config.alt_nicks.clone(),
            username: config.username.clone(),
            realname: config.realname.clone(),
            sasl: config.sasl.as_ref().map(|sasl| SaslCredentials {
                mechanism: sasl.mechanism,
                account: sasl.account.clone(),
                password,
            }),
            connect_commands: config.connect_commands.clone(),
            autojoin: config.autojoin.clone(),
            quit_message: config.quit_message.clone(),
            part_message: config.part_message.clone(),
            away_message: config.away_message.clone(),
        }
    }
}

#[derive(Debug, Default, Clone)]
pub(crate) struct MemberState {
    pub(crate) nick: String,
    pub(crate) account: Option<String>,
    pub(crate) prefixes: Vec<String>,
    pub(crate) away: Option<String>,
    pub(crate) realname: Option<String>,
}

#[derive(Debug, Default)]
pub(crate) struct ChannelState {
    pub(crate) name: TargetName,
    pub(crate) topic: Option<Topic>,
    pub(crate) modes: String,
    pub(crate) joined: bool,
    /// The user asked to be in here and has not left.
    pub(crate) rejoin: bool,

    pub(crate) members: HashMap<String, MemberState>,
    pub(crate) names: Vec<MemberState>,
    pub(crate) unread: u32,
    pub(crate) highlights: u32,
}

#[derive(Debug)]
pub(crate) struct QueryState {
    pub(crate) nick: TargetName,
    pub(crate) account: Option<String>,
    pub(crate) unread: u32,
    pub(crate) online: bool,
}

#[derive(Debug)]
pub(crate) struct UnreadAt {
    pub(crate) timestamp: OffsetDateTime,
    pub(crate) highlight: bool,
}

/// What became of a reader's ask for the page behind what they hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageBack {
    /// It went out under this label, and the batch carrying that label is the
    /// answer.
    Asked(String),
    /// Nothing went out and nothing will.
    Refused,
    /// Nothing went out because the conversation's own first page is already
    /// coming.
    Deferred,
}

/// How far one conversation's gap fill has got, and which way it is walking.
#[derive(Debug, Default)]
pub(crate) struct GapFill {
    pages: u32,
    /// `None` while the walk is still going forward.
    frontier: Option<String>,
}

/// The two ends of a page of a gap, which is what decides the next request:
/// walking forward carries on from the newest of it, walking back from the
/// oldest.
pub(crate) struct GapPage {
    pub(crate) newest: String,
    pub(crate) newest_msgid: Option<String>,
    pub(crate) oldest: String,
    pub(crate) oldest_msgid: Option<String>,
}

#[derive(Debug)]
pub(crate) struct BatchState {
    pub(crate) kind: String,
    pub(crate) opening: Message,
    pub(crate) source: MessageSource,
    /// The `label` of the request this batch answers, where the server sent
    /// one.
    pub(crate) label: Option<String>,
    /// The conversation the batch names, taken from its own parameter rather
    /// than from what arrives inside it.
    pub(crate) target: Option<String>,
    pub(crate) messages: Vec<ChatMessage>,
}

#[derive(Debug)]
struct PendingSend {
    /// What the transport calls the line this message went out on.
    ticket: u64,
    label: Option<String>,
    message: ChatMessage,
}

pub struct SessionState {
    pub(crate) config: SessionConfig,
    pub(crate) isupport: ISupport,
    pub(crate) caps: Caps,
    pub(crate) nick: String,
    /// What raises a conversation beside the nick.
    pub(crate) highlight_words: Vec<String>,
    /// Whose lines never raise one, whatever they say.
    pub(crate) hushed_nicks: Vec<String>,
    /// Conversations that may not interrupt the reader, as the store holds
    /// them: an empty string among them is the whole network.
    pub(crate) muted: Vec<TargetName>,
    /// People the reader does not want to hear from, as the store holds them.
    pub(crate) ignored: Vec<String>,
    pub(crate) watched: Vec<String>,
    pub(crate) user: Option<String>,
    pub(crate) host: Option<String>,
    pub(crate) account: Option<String>,
    pub(crate) channels: HashMap<String, ChannelState>,
    pub(crate) queries: HashMap<String, QueryState>,
    /// Folded nick to the spelling sent to the server.
    monitored: HashMap<String, String>,
    /// Nicks a whois is outstanding for that nobody typed: the inspector asks
    /// for one when it is opened on somebody whose real name is not known.
    quiet_whois: HashSet<String>,
    /// Channels whose `NAMES` was asked for by hand, folded.
    pub(crate) named: HashSet<String>,
    /// Nicks a quiet whois has already gone out for on this connection, asked
    /// or answered.
    looked_up: HashSet<String>,
    /// Channels a `WHO` is outstanding for, folded.
    pending_who: HashSet<String>,
    /// Last status heard for a watched nick.
    watch_status: HashMap<String, bool>,
    /// Nicks a `WHOWAS` block is open for and has said something about, folded.
    whowas: HashSet<String>,
    /// Which of a channel's mode lists an entry has arrived under, folded
    /// channel and list.
    mode_lists_answered: HashSet<(String, ModeList)>,
    pub(crate) batches: HashMap<String, BatchState>,
    pub(crate) actions: Vec<Action>,
    pub(crate) registered: bool,
    status: ConnectionStatus,
    sasl: SaslStatus,
    /// The SCRAM exchange in flight, and whatever of a challenge has arrived so
    /// far.
    scram: Option<scram::Scram>,
    challenge: String,
    cap_ended: bool,
    sts_verified_transport: bool,
    sts_upgrade_port: Option<u16>,
    nick_attempt: usize,
    pending: Vec<PendingSend>,
    /// Numbers every line handed to the transport.
    next_ticket: u64,
    /// The highest ticket the transport has reported writing.
    written: u64,
    next_label: u64,
    /// Whether this client has told the server it is away, and who decided it.
    away: Option<AwaySource>,
    /// The last thing the window said about whether the reader is at it.
    idle: bool,
    ping: Option<(String, Instant)>,
    /// When a line last arrived from the server, which is what `keepalive`
    /// judges the connection by.
    last_heard: Instant,
    lag_ms: Option<u32>,
    /// Collected between `321` and `323`.
    listing: Vec<ChannelListing>,
    /// Where each conversation's record left off, folded target to timestamp:
    /// seeded from the archive at restore and moved on by every message that
    /// arrives.
    pub(crate) archived: HashMap<String, String>,
    pub(crate) read_markers: HashMap<String, OffsetDateTime>,
    pub(crate) unread_at: HashMap<String, Vec<UnreadAt>>,
    /// The near side of "while I was away": where this client's record left off
    /// the last time it had a connection.
    away_since: Option<String>,
    /// Conversations with an outstanding gap request, and how far each has got.
    pub(crate) gap_fills: HashMap<String, GapFill>,
    /// The page-back requests still waiting for a batch, by the label that will
    /// name the answer.
    pub(crate) page_backs: HashMap<String, String>,
    /// Labels the typing notifications this client sent on its own went out
    /// under, so an answer to one can be told from an answer to something the
    /// reader said (#591).
    typing_labels: VecDeque<String>,
    /// The password and email a guided registration was given.
    pub(crate) registration_secrets: Option<(String, String)>,
    /// The key each channel was last asked to be joined with, folded.
    pub(crate) channel_keys: HashMap<String, String>,
    /// Conversations whose first page of history has been asked for and not
    /// answered yet, folded.
    pub(crate) first_pages: HashSet<String>,
    /// `draft/metadata-2` values this client follows, by folded nick or channel.
    pub(crate) metadata: HashMap<String, HashMap<String, String>>,
    pub(crate) metadata_syncs: Vec<(String, Instant)>,
    pub(crate) metadata_subscribed: bool,
    pub(crate) own_metadata: HashSet<String>,
    /// Each voice room as the window was last told it, by folded channel.
    #[cfg(feature = "calls")]
    pub(crate) rooms_shown: HashMap<String, ircx_ipc::VoiceRoom>,
    /// The voice room this end is in; one at a time.
    #[cfg(feature = "calls")]
    pub(crate) room: Option<crate::rooms::RoomRecord>,
    /// Files moving between this session and one other person, oldest first.
    #[cfg(feature = "dcc")]
    pub(crate) transfers: Vec<TransferRecord>,
    /// Names the next passive offer this client makes.
    #[cfg(feature = "dcc")]
    pub(crate) next_transfer_token: u64,
    /// Every call this session has rung or been rung for, newest last.
    #[cfg(feature = "calls")]
    pub(crate) calls: Vec<CallRecord>,
    /// What signs this end's handshakes.
    #[cfg(feature = "calls")]
    pub(crate) identity: Option<std::sync::Arc<crate::identity::Identity>>,
    /// The key each person last presented on this network, by folded nick.
    #[cfg(feature = "calls")]
    pub(crate) call_keys: HashMap<String, ircx_store::KnownKey>,
}

impl SessionState {
    pub fn new(config: SessionConfig) -> Self {
        let sasl = match config.sasl {
            Some(_) => SaslStatus::InProgress,
            None => SaslStatus::NotConfigured,
        };
        Self {
            nick: config.nick.clone(),
            highlight_words: Vec::new(),
            hushed_nicks: Vec::new(),
            muted: Vec::new(),
            ignored: Vec::new(),
            watched: Vec::new(),
            config,
            isupport: ISupport::default(),
            caps: Caps::default(),
            user: None,
            host: None,
            account: None,
            channels: HashMap::new(),
            queries: HashMap::new(),
            monitored: HashMap::new(),
            quiet_whois: HashSet::new(),
            channel_keys: HashMap::new(),
            named: HashSet::new(),
            looked_up: HashSet::new(),
            pending_who: HashSet::new(),
            watch_status: HashMap::new(),
            whowas: HashSet::new(),
            mode_lists_answered: HashSet::new(),
            batches: HashMap::new(),
            actions: Vec::new(),
            registered: false,
            status: ConnectionStatus::Disconnected,
            sasl,
            scram: None,
            challenge: String::new(),
            cap_ended: false,
            sts_verified_transport: false,
            sts_upgrade_port: None,
            nick_attempt: 0,
            pending: Vec::new(),
            next_ticket: 1,
            written: 0,
            next_label: 1,
            away: None,
            idle: false,
            ping: None,
            last_heard: Instant::now(),
            lag_ms: None,
            listing: Vec::new(),
            archived: HashMap::new(),
            read_markers: HashMap::new(),
            unread_at: HashMap::new(),
            away_since: None,
            gap_fills: HashMap::new(),
            page_backs: HashMap::new(),
            typing_labels: VecDeque::new(),
            registration_secrets: None,
            first_pages: HashSet::new(),
            metadata: HashMap::new(),
            metadata_syncs: Vec::new(),
            metadata_subscribed: false,
            own_metadata: HashSet::new(),
            #[cfg(feature = "calls")]
            rooms_shown: HashMap::new(),
            #[cfg(feature = "calls")]
            room: None,
            #[cfg(feature = "dcc")]
            transfers: Vec::new(),
            #[cfg(feature = "dcc")]
            next_transfer_token: 0,
            #[cfg(feature = "calls")]
            calls: Vec::new(),
            #[cfg(feature = "calls")]
            identity: None,
            #[cfg(feature = "calls")]
            call_keys: HashMap::new(),
        }
    }

    pub fn network_id(&self) -> &NetworkId {
        &self.config.network
    }

    /// Puts back the conversations the last run had open, before the socket is
    /// dialled, so they are in the sidebar while the network is still
    /// connecting.
    pub fn restore(&mut self, targets: Vec<Restored>) -> Vec<Action> {
        for restored in targets {
            let name = restored.target.name().to_string();
            let key = self.fold(&name);
            // Before the match: a query's history is worth asking for too, even
            // though nothing requests one yet.
            if let Some(newest) = restored.newest {
                self.archived.insert(key.clone(), newest);
            }
            match restored.target {
                OpenTarget::Channel(_) => {
                    self.channel_entry(&key, &name).rejoin = true;
                    if let Some(joined_with) = restored.key {
                        self.channel_keys.insert(key.clone(), joined_with);
                    }
                    self.emit_channel(&key);
                }
                OpenTarget::Query(nick) => self.touch_query(&nick, None),
            }
        }
        self.away_since = self.newest_held();
        self.drain()
    }

    pub fn snapshot(&self) -> Network {
        Network {
            id: self.config.network.clone(),
            name: self.config.name.clone(),
            host: self.config.host.clone(),
            port: self.config.port,
            tls: self.config.tls,
            status: self.status.clone(),
            configured_nick: self.config.nick.clone(),
            current_nick: self.registered.then(|| self.nick.clone()),
            sasl: self.sasl.clone(),
            caps_enabled: self.caps.enabled(),
            lag_ms: self.lag_ms,
        }
    }

    pub fn channels(&self) -> Vec<Channel> {
        self.channels.keys().map(|key| self.channel(key)).collect()
    }

    pub fn queries(&self) -> Vec<Query> {
        self.queries.keys().map(|key| self.query(key)).collect()
    }

    pub fn members(&self, channel: &str) -> Vec<Member> {
        self.channels
            .get(&self.fold(channel))
            .map(|channel| self.member_list(channel))
            .unwrap_or_default()
    }

    /// The name a person would recognise: what `NETWORK` said, else what the
    /// user called it.
    pub fn network_name(&self) -> &str {
        self.isupport
            .network
            .as_deref()
            .unwrap_or(&self.config.name)
    }

    pub fn on_connecting(&mut self) -> Vec<Action> {
        self.set_status(ConnectionStatus::Connecting);
        self.drain()
    }

    pub fn enforce_sts(&mut self, port: u16) {
        self.config.port = port;
        self.config.tls = true;
        self.config.tls_verify = true;
        self.sts_upgrade_port = Some(port);
    }

    pub fn on_reconnect_wait(&mut self, seconds: u32) -> Vec<Action> {
        self.set_status(ConnectionStatus::Reconnecting {
            in_seconds: seconds,
        });
        self.drain()
    }

    /// `tls` is what the handshake actually negotiated, and `None` means the
    /// socket is in the clear.
    pub fn on_connected(&mut self, tls: Option<TlsInfo>) -> Vec<Action> {
        self.reset_connection_state();
        self.sts_verified_transport = tls.is_some() && self.config.tls_verify;
        self.set_status(ConnectionStatus::Registering);
        let host = self.config.host.clone();
        let text = match tls {
            Some(info) => format!("Connected to {host} over {info}"),
            None => format!("Connected to {host} without TLS"),
        };
        self.note(SERVER_TARGET, MessageKind::Client, text);

        self.send_line("CAP LS 302".into());
        self.send_command("NICK", &[&self.nick.clone()]);
        let username = self.config.username.clone();
        let realname = self.config.realname.clone();
        self.send_command("USER", &[&username, "0", "*", &realname]);
        self.drain()
    }

    pub fn on_disconnected(&mut self, reason: &str) -> Vec<Action> {
        // Where the record left off, taken while it is still true: nothing
        // arrives between here and the next welcome, so this is the moment the
        // gap starts.
        self.away_since = self.newest_held();
        #[cfg(feature = "calls")]
        self.calls_disconnected();
        #[cfg(feature = "calls")]
        self.room_disconnected();
        self.reset_connection_state();
        #[cfg(feature = "calls")]
        self.refresh_voice_rooms();
        self.set_status(ConnectionStatus::Disconnected);
        self.note(
            SERVER_TARGET,
            MessageKind::Client,
            format!("Disconnected from {} — {reason}", self.network_name()),
        );
        self.drain()
    }

    pub fn on_line(&mut self, line: &str) -> Vec<Action> {
        // Before the parse, because a line this client cannot read is still
        // the server having said something.
        self.last_heard = Instant::now();
        let line = self.redact_registration(line);
        self.emit(IrcxEvent::RawLine {
            network: self.config.network.clone(),
            outgoing: false,
            line: self.redact_incoming(&line),
        });
        // The conversation and the archive are made from what is parsed.
        let line = match self.is_own(&line) {
            true => hide_told_to_service(&line),
            false => line,
        };
        match Message::parse(&line) {
            Ok(message) => self.handle(&message),
            // A line we cannot parse is the server's problem, not the user's.
            Err(error) => debug!(%error, line, "dropped an unparseable line"),
        }
        #[cfg(feature = "calls")]
        self.refresh_voice_rooms();
        self.drain()
    }

    /// `echo-message` returns what the reader told a service, so their own
    /// lines are the ones that can hold a password.
    fn redact_incoming(&self, line: &str) -> String {
        match self.is_own(line) {
            true => redact_echo(line),
            false => line.to_string(),
        }
    }

    /// Whether the server gives the reader as the source of this line.
    fn is_own(&self, line: &str) -> bool {
        let (head, _) = split_head(line);
        let source = head.split(' ').find_map(|word| word.strip_prefix(':'));
        let nick = source.and_then(|source| source.split('!').next());
        nick.is_some_and(|nick| self.is_me(nick))
    }

    fn redact_registration(&self, line: &str) -> String {
        let Some((password, email)) = &self.registration_secrets else {
            return line.to_string();
        };
        // An empty needle matches between every pair of characters, and a
        // registration with no email address holds one.
        let line = match email.is_empty() {
            true => line.to_string(),
            false => line.replace(email, "<email>"),
        };
        match password.is_empty() {
            true => line,
            false => line.replace(password, "<credentials>"),
        }
    }

    /// Measures the round trip so the UI can show lag, and gives up on a
    /// connection that has gone quiet.
    pub fn keepalive(&mut self) -> Vec<Action> {
        if !self.registered {
            return self.drain();
        }
        if let Some((_, sent)) = &self.ping {
            if self.last_heard < *sent {
                self.actions.push(Action::Stalled {
                    reason: "the server stopped answering".into(),
                });
                return self.drain();
            }
        }
        self.sync_metadata_due(Instant::now());
        let token = format!("ircx{}", self.next_label);
        self.next_label += 1;
        self.ping = Some((token.clone(), Instant::now()));
        self.send_command("PING", &[&token]);
        self.drain()
    }

    /// Replaces the words that raise a conversation beside the nick.
    pub fn set_highlight_words(&mut self, words: Vec<String>) {
        self.highlight_words = words;
    }

    pub fn set_hushed_nicks(&mut self, nicks: Vec<String>) {
        self.hushed_nicks = nicks;
    }

    /// Whether this sender's lines are allowed to interrupt.
    pub(crate) fn is_hushed(&self, nick: &str) -> bool {
        crate::text::hushes(nick, &self.hushed_nicks)
    }

    /// Whether this conversation may interrupt the reader.
    pub(crate) fn is_muted(&self, key: &str) -> bool {
        self.muted
            .iter()
            .any(|muted| muted.is_empty() || self.fold(muted) == key)
    }

    /// Replaces what is muted, and says so about every conversation on the
    /// screen.
    pub fn set_muted(&mut self, muted: Vec<TargetName>) -> Vec<Action> {
        self.muted = muted;
        let channels: Vec<String> = self.channels.keys().cloned().collect();
        for key in channels {
            self.emit_channel(&key);
        }
        let queries: Vec<String> = self.queries.keys().cloned().collect();
        for key in queries {
            self.emit_query(&key);
        }
        self.drain()
    }

    /// Whether this is somebody the reader asked not to hear from.
    pub(crate) fn is_ignored(&self, nick: &str) -> bool {
        let folded = self.fold(nick);
        self.ignored.iter().any(|name| self.fold(name) == folded)
    }

    /// Replaces who is ignored: the whole set, as the store holds it.
    pub fn set_ignored(&mut self, ignored: Vec<String>) -> Vec<Action> {
        self.ignored = ignored;
        #[cfg(feature = "calls")]
        self.calls_ignored();
        self.say_who_is_ignored();
        self.drain()
    }

    /// Starts or stops ignoring one person, from the composer or a rename.
    pub(crate) fn ignore(&mut self, nick: &str, ignored: bool) {
        let already = self.is_ignored(nick);
        if already == ignored {
            return;
        }
        match ignored {
            true => self.ignored.push(nick.to_string()),
            false => {
                let folded = self.fold(nick);
                self.ignored = self
                    .ignored
                    .iter()
                    .filter(|name| self.fold(name) != folded)
                    .cloned()
                    .collect();
            }
        }
        #[cfg(feature = "calls")]
        self.calls_ignored();
        self.say_who_is_ignored();
        self.actions.push(Action::Ignore {
            nick: nick.to_string(),
            ignored,
        });
    }

    /// The whole set, every time it moves.
    fn say_who_is_ignored(&mut self) {
        self.emit(IrcxEvent::IgnoredChanged {
            network: self.config.network.clone(),
            nicks: self.ignored.clone(),
        });
    }

    pub fn mark_read(&mut self, target: &str) -> Vec<Action> {
        let key = self.fold(target);
        let mut conversation = None;
        if let Some(channel) = self.channels.get_mut(&key) {
            conversation = Some(channel.name.clone());
            if channel.unread != 0 || channel.highlights != 0 {
                channel.unread = 0;
                channel.highlights = 0;
                self.emit_channel(&key);
            }
        } else if let Some(query) = self.queries.get_mut(&key) {
            conversation = Some(query.nick.clone());
            if query.unread != 0 {
                query.unread = 0;
                self.emit_query(&key);
            }
        }
        self.unread_at.remove(&key);
        if let Some((target, timestamp, parameter)) = conversation
            .filter(|_| self.caps.is_enabled("draft/read-marker"))
            .and_then(|target| {
                let value = self.archived.get(&key)?;
                Some((
                    target,
                    crate::read_marker::timestamp(value)?,
                    crate::read_marker::parameter(value)?,
                ))
            })
            .filter(|(_, timestamp, _)| {
                self.read_markers
                    .get(&key)
                    .is_none_or(|read| read < timestamp)
            })
        {
            self.read_markers.insert(key, timestamp);
            self.send_command("MARKREAD", &[&target, &parameter]);
        }
        self.drain()
    }

    /// Applies a fact about a person to every roster they are in, and emits
    /// where it changed something.
    fn update_member(&mut self, nick: &str, mut change: impl FnMut(&mut MemberState) -> bool) {
        let folded = self.fold(nick);
        let keys: Vec<String> = self
            .channels
            .iter()
            .filter(|(_, channel)| channel.members.contains_key(&folded))
            .map(|(key, _)| key.clone())
            .collect();
        for key in keys {
            let changed = self
                .channels
                .get_mut(&key)
                .and_then(|channel| channel.members.get_mut(&folded))
                .is_some_and(&mut change);
            if changed {
                self.emit_member(&key, &folded);
            }
        }
    }

    fn set_realname(&mut self, nick: &str, realname: String) {
        self.update_member(nick, |member| {
            match member.realname.as_deref() == Some(realname.as_str()) {
                true => false,
                false => {
                    member.realname = Some(realname.clone());
                    true
                }
            }
        });
    }

    /// Asks the server about somebody without drawing the answer.
    pub fn look_up(&mut self, nick: &str) -> Vec<Action> {
        let folded = self.fold(nick);
        if self.registered && self.looked_up.insert(folded.clone()) {
            self.quiet_whois.insert(folded);
            self.send_command("WHOIS", &[nick]);
        }
        self.drain()
    }

    pub(crate) fn drain(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.actions)
    }

    fn handle(&mut self, message: &Message) {
        match &message.command {
            Command::Named(name) => {
                let name = name.to_ascii_uppercase();
                match name.as_str() {
                    "PING" => {
                        let token = message.params.last().cloned().unwrap_or_default();
                        self.send_command("PONG", &[&token]);
                    }
                    "PONG" => self.handle_pong(message),
                    "CHATHISTORY" => self.handle_chathistory(message),
                    "ERROR" => {
                        let reason = message.params.last().cloned().unwrap_or_default();
                        self.notice(
                            Severity::Error,
                            format!("{} closed the connection — {reason}", self.network_name()),
                            &message.raw,
                        );
                    }
                    "CAP" => self.handle_cap(message),
                    "AUTHENTICATE" => self.handle_authenticate(message),
                    "PRIVMSG" | "NOTICE" => self.handle_privmsg(message, &name),
                    "TAGMSG" => self.handle_tagmsg(message),
                    "JOIN" => self.handle_join(message),
                    "PART" => self.handle_part(message),
                    "QUIT" => self.handle_quit(message),
                    "KICK" => self.handle_kick(message),
                    "NICK" => self.handle_nick(message),
                    "SETNAME" => self.handle_setname(message),
                    "MODE" => self.handle_mode(message),
                    "TOPIC" => self.handle_topic(message),
                    "INVITE" => self.handle_invite(message),
                    "AWAY" => self.handle_away(message),
                    "ACCOUNT" => self.handle_account(message),
                    "CHGHOST" => self.handle_chghost(message),
                    "BATCH" => self.handle_batch(message),
                    "MARKREAD" => self.handle_markread(message),
                    "REGISTER" | "VERIFY" => self.handle_registration(&name, message),
                    "REDACT" => self.handle_redact(message),
                    "METADATA" => self.handle_metadata(message),
                    "FAIL" | "WARN" | "NOTE" => self.handle_standard_reply(&name, message),
                    _ => debug!(command = name, "no handler for this command"),
                }
            }
            Command::Numeric(code) => self.handle_numeric(*code, message),
        }
    }

    /// An IRCv3 standard reply: the server explaining itself in a sentence
    /// meant for a person, with a machine-readable code beside it.
    fn handle_standard_reply(&mut self, kind: &str, message: &Message) {
        // A refusal is an answer.
        if kind == "FAIL" {
            if let Some(label) = message.tag("label") {
                if self.page_backs.remove(label).is_some() {
                    self.actions.push(Action::PagedBack {
                        label: label.to_string(),
                        more: false,
                    });
                }
            }
        }
        let severity = match kind {
            "FAIL" => Severity::Error,
            "WARN" => Severity::Warning,
            _ => Severity::Info,
        };
        let command = message.param(0).unwrap_or("*");
        let code = message.param(1).unwrap_or_default();
        // Below three parameters there is no description, only the code: the
        // reply is malformed, and the code is all there is to pass on.
        let described = message.params.len() >= 3;
        let text = match (described, message.params.last()) {
            (true, Some(description)) if !description.trim().is_empty() => description.clone(),
            _ if command == "*" => format!("{} sent {code}", self.network_name()),
            _ => format!("{} sent {code} about {command}", self.network_name()),
        };

        self.notice(severity, text.clone(), &message.raw);
        self.note(SERVER_TARGET, MessageKind::Client, text);
    }

    /// What a server says about an account this client asked it to make.
    fn handle_registration(&mut self, kind: &str, message: &Message) {
        let outcome = message.param(0).unwrap_or_default().to_ascii_uppercase();
        let account = message.param(1).unwrap_or_default().to_string();
        // Below three parameters there is no description, only the outcome.
        let described = (message.params.len() >= 3)
            .then(|| message.params.last())
            .flatten()
            .filter(|text| !text.trim().is_empty())
            .cloned();
        let text = described.unwrap_or_else(|| match outcome.as_str() {
            "SUCCESS" => format!("{account} is registered on {}", self.network_name()),
            // A word this client does not know is still the server talking
            // about the account, and saying so beats saying nothing.
            _ => format!("{} sent {kind} {outcome}", self.network_name()),
        });

        self.notice(Severity::Info, text.clone(), &message.raw);
        self.note(SERVER_TARGET, MessageKind::Client, text);
        if kind == "REGISTER" && outcome == "VERIFICATION_REQUIRED" {
            self.note(
                SERVER_TARGET,
                MessageKind::Client,
                "Run /verify with the code once it arrives.".into(),
            );
        }
    }

    pub(crate) fn notice(&mut self, severity: Severity, text: String, detail: &str) {
        self.emit(IrcxEvent::Notice {
            network: Some(self.config.network.clone()),
            severity,
            text,
            detail: (!detail.is_empty()).then(|| detail.to_string()),
        });
    }

    fn set_status(&mut self, status: ConnectionStatus) {
        self.status = status.clone();
        self.emit(IrcxEvent::ConnectionChanged {
            network: self.config.network.clone(),
            status,
        });
    }

    fn set_sasl(&mut self, status: SaslStatus) {
        self.sasl = status.clone();
        self.emit(IrcxEvent::SaslChanged {
            network: self.config.network.clone(),
            status,
        });
    }

    /// The newest thing any conversation holds, the console included.
    fn newest_held(&self) -> Option<String> {
        self.archived.values().max().cloned()
    }

    fn reset_connection_state(&mut self) {
        self.caps.forget_all();
        self.reset_metadata();
        self.isupport = ISupport::default();
        self.monitored.clear();
        self.pending_who.clear();
        // A new connection is a new roster, and what the `WHO` on join fills is
        // filled again.
        self.looked_up.clear();
        self.registered = false;
        self.cap_ended = false;
        self.sts_verified_transport = false;
        self.nick_attempt = 0;
        self.nick = self.config.nick.clone();
        self.user = None;
        self.host = None;
        self.account = None;
        self.batches.clear();
        // A batch abandoned above is a page somebody is still waiting for, and
        // the next connection will answer nothing under the old label.
        for (label, _) in self.page_backs.drain() {
            self.actions.push(Action::PagedBack { label, more: false });
        }
        // The batches that would have cleared these are among the ones
        // abandoned above, and the next connection rejoins and asks again.
        self.first_pages.clear();
        self.abandon_unwritten();
        self.away = None;
        self.ping = None;
        self.last_heard = Instant::now();
        self.lag_ms = None;
        // A spent exchange left here would swallow the next connection's
        // `AUTHENTICATE +`.
        self.scram = None;
        self.challenge.clear();
        self.sasl = match self.config.sasl {
            Some(_) => SaslStatus::InProgress,
            None => SaslStatus::NotConfigured,
        };

        let keys: Vec<String> = self.channels.keys().cloned().collect();
        for key in keys {
            if let Some(channel) = self.channels.get_mut(&key) {
                channel.joined = false;
                channel.members.clear();
                channel.names.clear();
            }
        }
    }

    pub(crate) fn is_me(&self, nick: &str) -> bool {
        self.isupport.casemapping.equal(nick, &self.nick)
    }

    /// The name this conversation is already known by, for a target that may
    /// have arrived under a different casing.
    pub(crate) fn canonical(&self, target: &str) -> String {
        let key = self.fold(target);
        if let Some(channel) = self.channels.get(&key) {
            return channel.name.clone();
        }
        if let Some(query) = self.queries.get(&key) {
            return query.nick.clone();
        }
        target.to_string()
    }

    /// The casing a person is already known by, for a reaction that may have
    /// arrived under a different one.
    pub(crate) fn canonical_nick(&self, nick: &str) -> String {
        if self.is_me(nick) {
            return self.nick.clone();
        }
        let folded = self.fold(nick);
        self.channels
            .values()
            .find_map(|channel| channel.members.get(&folded))
            .map_or_else(|| nick.to_string(), |member| member.nick.clone())
    }

    pub(crate) fn fold(&self, name: &str) -> String {
        self.isupport.casemapping.fold(name)
    }

    pub(crate) fn known_account(&self, nick: &str) -> Option<String> {
        let folded = self.fold(nick);
        self.channels
            .values()
            .find_map(|channel| channel.members.get(&folded))
            .and_then(|member| member.account.clone())
    }
}

/// `333` carries the time as whole seconds since the epoch.
fn rfc3339(epoch: &str) -> Option<String> {
    let seconds: i64 = epoch.trim().parse().ok()?;
    time::OffsetDateTime::from_unix_timestamp(seconds)
        .ok()?
        .format(&time::format_description::well_known::Rfc3339)
        .ok()
}

/// A date a person can read, for a sentence a person will read.
fn readable(rfc3339: &str) -> Option<String> {
    let at = time::OffsetDateTime::parse(rfc3339, &time::format_description::well_known::Rfc3339)
        .ok()?;
    Some(format!(
        "{}-{:02}-{:02} at {:02}:{:02} UTC",
        at.year(),
        u8::from(at.month()),
        at.day(),
        at.hour(),
        at.minute(),
    ))
}

/// How long somebody has been quiet, coarsely.
fn idle_for(seconds: i64) -> String {
    match seconds {
        s if s < 0 => "an unknown time".to_string(),
        s if s < 90 => format!("{s} seconds"),
        s if s < 90 * 60 => format!("{} minutes", s / 60),
        s if s < 48 * 3600 => format!("{} hours", s / 3600),
        s => format!("{} days", s / 86_400),
    }
}

fn set_prefix(member: &mut MemberState, prefix: char, adding: bool) {
    let prefix = prefix.to_string();
    match adding {
        true if !member.prefixes.contains(&prefix) => member.prefixes.push(prefix),
        false => member.prefixes.retain(|held| *held != prefix),
        true => {}
    }
}

/// `728` and `729` name the mode they are about, between the channel and the
/// rest — `##ircx q hush!*@* somebody 1787952261`.
fn without_mode_letter(params: &[String], letter: char) -> Option<Vec<String>> {
    let named = params.get(1)?;
    if named.len() != 1 || !named.starts_with(letter) {
        return None;
    }
    let mut rest = params.to_vec();
    rest.remove(1);
    Some(rest)
}

/// One of the lists a channel keeps under a mode.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum ModeList {
    Ban,
    Exception,
    Invite,
    Quiet,
}

impl ModeList {
    /// What an entry says about the mask in front of it.
    fn entry(self, channel: &str) -> String {
        match self {
            ModeList::Ban => format!("is banned in {channel}"),
            ModeList::Exception => format!("is exempt from the bans in {channel}"),
            ModeList::Invite => format!("can join {channel} without an invitation"),
            // Not "muted": muting is what the reader does to a conversation of
            // their own, and this is the channel stopping somebody speaking in
            // it.
            ModeList::Quiet => format!("cannot speak in {channel}"),
        }
    }

    /// What the end of the list says when nothing came under it.
    fn empty(self, channel: &str) -> String {
        match self {
            ModeList::Ban => format!("Nobody is banned in {channel}"),
            ModeList::Exception => format!("Nobody is exempt from the bans in {channel}"),
            ModeList::Invite => format!("Nobody is on the invite list for {channel}"),
            ModeList::Quiet => format!("Nobody is stopped from speaking in {channel}"),
        }
    }
}

/// What a channel mode does, as a change somebody made.
fn channel_rule(letter: char, adding: bool) -> String {
    match (letter, adding) {
        ('m', true) => "moderated the channel".into(),
        ('m', false) => "took moderation off the channel".into(),
        ('i', true) => "made the channel invite only".into(),
        ('i', false) => "took invite-only off the channel".into(),
        ('k', true) => "put a key on the channel".into(),
        ('k', false) => "took the key off the channel".into(),
        ('t', true) => "locked the topic to ops".into(),
        ('t', false) => "let anybody set the topic".into(),
        ('n', true) => "blocked messages from outside the channel".into(),
        ('n', false) => "allowed messages from outside the channel".into(),
        ('s', true) => "made the channel secret".into(),
        ('s', false) => "took secrecy off the channel".into(),
        ('l', true) => "put a size limit on the channel".into(),
        ('l', false) => "took the size limit off the channel".into(),
        (other, true) => format!("set +{other} on the channel"),
        (other, false) => format!("took -{other} off the channel"),
    }
}

/// What a membership mode is called, for a reader rather than for a log.
fn standing(letter: char, adding: bool) -> String {
    let name = match letter {
        'q' => "owner".to_string(),
        'a' => "admin".to_string(),
        'o' => "ops".to_string(),
        'h' => "half-ops".to_string(),
        'v' => "voice".to_string(),
        other => format!("+{other}"),
    };
    match adding {
        true => format!("took {name}"),
        false => format!("lost {name}"),
    }
}

pub(crate) fn build(command: &str, params: &[&str]) -> Option<String> {
    let mut builder = MessageBuilder::new(command);
    for param in params {
        builder = builder.param(*param);
    }
    builder.build().ok().map(|message| message.to_line())
}

/// What somebody tells a service to prove who they are.
const CREDENTIAL_VERBS: &[&str] = &[
    "identify",
    "id",
    "register",
    "saregister",
    "setpass",
    "passwd",
    "password",
    "resetpass",
    "ghost",
    "release",
    "regain",
    "login",
    "auth",
];

/// What Serv, one service in front of the others, calls NickServ.
const SERV_ACCOUNT_GROUPS: &[&str] = &["nick", "nickserv", "ns", "account", "n"];

fn is_one_of(word: &str, words: &[&str]) -> bool {
    words.iter().any(|known| word.eq_ignore_ascii_case(known))
}

/// Splits off the tags and the source, which say nothing about the command.
fn split_head(line: &str) -> (&str, &str) {
    let mut body = line;
    for mark in ['@', ':'] {
        if body.starts_with(mark) {
            body = body.split_once(' ').map_or("", |(_, rest)| rest);
            body = body.trim_start_matches(' ');
        }
    }
    line.split_at(line.len() - body.len())
}

/// The raw log is a UI surface, so what is only ever a password does not reach
/// it.
fn redact(line: &str) -> String {
    let (head, body) = split_head(line);
    format!("{head}{}", redact_command(body))
}

/// The same for the reader's own message, sent back by the server. Only
/// messages: what the server adds to its other commands is no secret.
fn redact_echo(line: &str) -> String {
    let (head, body) = split_head(line);
    match redact_service_message(body) {
        Some(body) => format!("{head}{body}"),
        None => line.to_string(),
    }
}

fn redact_command(line: &str) -> String {
    let Some((command, rest)) = line.split_once(' ') else {
        return line.to_string();
    };
    if command.eq_ignore_ascii_case("AUTHENTICATE") {
        return match rest {
            "+" => line.to_string(),
            mechanism
                if mechanism.eq_ignore_ascii_case("PLAIN")
                    || mechanism.eq_ignore_ascii_case("EXTERNAL") =>
            {
                line.to_string()
            }
            _ => format!("{command} <credentials>"),
        };
    }
    if command.eq_ignore_ascii_case("PASS")
        || command.eq_ignore_ascii_case("OPER")
        || command.eq_ignore_ascii_case("REGISTER")
        || command.eq_ignore_ascii_case("VERIFY")
    {
        return format!("{command} <credentials>");
    }
    if command.eq_ignore_ascii_case("JOIN") {
        let (channels, key) = rest.split_once(' ').unwrap_or((rest, ""));
        return match key.is_empty() {
            true => line.to_string(),
            false => format!("{command} {channels} <credentials>"),
        };
    }
    // `/NS IDENTIFY` and the like, which some servers take as commands.
    let to_serv = command.eq_ignore_ascii_case("SERV");
    if to_serv || is_one_of(command, &["NICKSERV", "NS"]) {
        return match redact_service_text(rest.trim_start_matches(':'), to_serv) {
            Some(text) => format!("{command} {text}"),
            None => line.to_string(),
        };
    }
    redact_service_message(line).unwrap_or_else(|| line.to_string())
}

/// `PRIVMSG nickserv :identify hunter2` and its relatives, with the secret
/// taken out and the verb left in, so the log still says what was attempted.
fn redact_service_message(line: &str) -> Option<String> {
    let (command, rest) = line.split_once(' ')?;
    if !command.eq_ignore_ascii_case("PRIVMSG") && !command.eq_ignore_ascii_case("NOTICE") {
        return None;
    }
    let (target, text) = rest.split_once(" :")?;
    if target.starts_with('#') || target.starts_with('&') {
        return None;
    }
    let text = redact_service_text(text, is_serv(target))?;
    Some(format!("{command} {target} :{text}"))
}

/// The services that take an account's password. Unlike the raw log, a
/// conversation is what people read, so nothing said to anybody else is
/// touched. ChanServ is left out: what it registers is a channel.
/// `src/components/composer/commands.ts` has the same lists.
const ACCOUNT_SERVICES: &[&str] = &["NickServ", "Serv", "UserServ", "AuthServ"];

/// These go by a single letter, which only with their server is not a person.
const ACCOUNT_SERVICES_BY_SERVER: &[&str] = &["Q", "X"];

fn is_serv(target: &str) -> bool {
    let (nick, _) = target.split_once('@').unwrap_or((target, ""));
    nick.eq_ignore_ascii_case("Serv")
}

fn is_account_service(target: &str) -> bool {
    match target.split_once('@') {
        Some((nick, _)) => {
            is_one_of(nick, ACCOUNT_SERVICES) || is_one_of(nick, ACCOUNT_SERVICES_BY_SERVER)
        }
        None => is_one_of(target, ACCOUNT_SERVICES),
    }
}

/// `text` as the conversation and the archive get it: without the password, if
/// it tells a service one.
pub(crate) fn as_shown(target: &str, text: &str) -> String {
    match is_account_service(target) {
        true => redact_service_text(text, is_serv(target)),
        false => None,
    }
    .unwrap_or_else(|| text.to_string())
}

/// The same for the reader's own line, as the server echoes it.
fn hide_told_to_service(line: &str) -> String {
    let (_, body) = split_head(line);
    let target = body.split(' ').nth(1).unwrap_or_default();
    match is_account_service(target) {
        true => redact_echo(line),
        false => line.to_string(),
    }
}

fn redact_service_text(text: &str, to_serv: bool) -> Option<String> {
    let (first, rest) = split_word(text);
    let (group, verb, secret) = if to_serv && is_one_of(first, SERV_ACCOUNT_GROUPS) {
        let (verb, secret) = split_word(rest);
        (format!("{first} "), verb, secret)
    } else {
        (String::new(), first, rest)
    };
    (is_one_of(verb, CREDENTIAL_VERBS) && !secret.is_empty())
        .then(|| format!("{group}{verb} <credentials>"))
}

/// The first word, and what follows it.
fn split_word(text: &str) -> (&str, &str) {
    let text = text.trim_start();
    text.split_once(char::is_whitespace)
        .map_or((text, ""), |(word, rest)| (word, rest.trim_start()))
}

#[cfg(test)]
mod redaction {
    use super::{redact, redact_echo};

    #[test]
    fn keeps_a_line_that_carries_no_secret() {
        assert_eq!(redact("PRIVMSG #ircx :hello"), "PRIVMSG #ircx :hello");
        assert_eq!(redact("AUTHENTICATE PLAIN"), "AUTHENTICATE PLAIN");
        assert_eq!(redact("AUTHENTICATE +"), "AUTHENTICATE +");
        assert_eq!(redact("authenticate PLAIN"), "authenticate PLAIN");
        assert_eq!(redact("AuThEnTiCaTe +"), "AuThEnTiCaTe +");
        assert_eq!(redact("PASSWORD_RESET foo"), "PASSWORD_RESET foo");
    }

    #[test]
    fn takes_out_a_payload_that_is_only_ever_a_password() {
        assert_eq!(
            redact("AUTHENTICATE aGVsbG8="),
            "AUTHENTICATE <credentials>"
        );
        assert_eq!(redact("PASS hunter2"), "PASS <credentials>");
        assert_eq!(redact("OPER syk hunter2"), "OPER <credentials>");
        assert_eq!(redact("JOIN #vault hunter2"), "JOIN #vault <credentials>");
        assert_eq!(redact("JOIN #public"), "JOIN #public");
    }

    #[test]
    fn takes_out_credentials_regardless_of_command_case() {
        for (line, expected) in [
            ("authenticate aGVsbG8=", "authenticate <credentials>"),
            ("AuThEnTiCaTe aGVsbG8=", "AuThEnTiCaTe <credentials>"),
            ("pass hunter2", "pass <credentials>"),
            ("PaSs hunter2", "PaSs <credentials>"),
            ("oper syk hunter2", "oper <credentials>"),
            ("OpEr syk hunter2", "OpEr <credentials>"),
            (
                "privmsg NickServ :identify hunter2",
                "privmsg NickServ :identify <credentials>",
            ),
            (
                "PrIvMsG NickServ :identify hunter2",
                "PrIvMsG NickServ :identify <credentials>",
            ),
            (
                "notice NickServ :setpass syk key new",
                "notice NickServ :setpass <credentials>",
            ),
            (
                "NoTiCe NickServ :setpass syk key new",
                "NoTiCe NickServ :setpass <credentials>",
            ),
        ] {
            assert_eq!(redact(line), expected);
        }
    }

    /// #269: a connect command put one of these in a log that was then pasted
    /// into a bug report.
    #[test]
    fn takes_out_what_a_service_was_told() {
        assert_eq!(
            redact("PRIVMSG nickserv :identify hunter2"),
            "PRIVMSG nickserv :identify <credentials>"
        );
        assert_eq!(
            redact("PRIVMSG NickServ :GHOST syk hunter2"),
            "PRIVMSG NickServ :GHOST <credentials>"
        );
        assert_eq!(
            redact("NOTICE nickserv :setpass syk key new"),
            "NOTICE nickserv :setpass <credentials>"
        );
    }

    /// The log exists to show messages, so hiding one by sniffing its text is
    /// the thing it must not do.
    #[test]
    fn leaves_a_channel_alone_however_it_reads() {
        assert_eq!(
            redact("PRIVMSG #ircx :identify yourself"),
            "PRIVMSG #ircx :identify yourself"
        );
        assert_eq!(
            redact("PRIVMSG &local :register your account"),
            "PRIVMSG &local :register your account"
        );
        assert_eq!(
            redact("pRiVmSg #ircx :identify yourself"),
            "pRiVmSg #ircx :identify yourself"
        );
    }

    /// A verb with nothing after it is somebody asking for the syntax.
    #[test]
    fn leaves_a_verb_with_no_secret_after_it() {
        assert_eq!(
            redact("PRIVMSG nickserv :identify"),
            "PRIVMSG nickserv :identify"
        );
        assert_eq!(redact("PRIVMSG nickserv :help"), "PRIVMSG nickserv :help");
    }

    /// Serv takes the service it stands in front of as its first word.
    #[test]
    fn takes_out_what_serv_was_told_for_nickserv() {
        for (line, expected) in [
            (
                "PRIVMSG Serv :nick identify syk hunter2",
                "PRIVMSG Serv :nick identify <credentials>",
            ),
            (
                "PRIVMSG serv :NS  REGISTER hunter2",
                "PRIVMSG serv :NS REGISTER <credentials>",
            ),
            (
                "PRIVMSG Serv :account passwd hunter2 hunter3 hunter3",
                "PRIVMSG Serv :account passwd <credentials>",
            ),
            (
                "SERV nick identify syk hunter2",
                "SERV nick identify <credentials>",
            ),
            ("NS identify syk hunter2", "NS identify <credentials>"),
            (
                "nickserv :register hunter2",
                "nickserv register <credentials>",
            ),
        ] {
            assert_eq!(redact(line), expected);
        }
        for line in [
            "PRIVMSG Serv :nick identify",
            "PRIVMSG Serv :nick help identify",
            "PRIVMSG Serv :chan register #ircx",
            "SERV chan register #ircx",
            "PRIVMSG alice :nick register soon",
        ] {
            assert_eq!(redact(line), line);
        }
    }

    /// `labeled-response` puts a tag in front of everything the reader sends.
    #[test]
    fn takes_out_credentials_behind_tags_and_a_source() {
        assert_eq!(
            redact("@label=ircx-1 PRIVMSG NickServ :identify hunter2"),
            "@label=ircx-1 PRIVMSG NickServ :identify <credentials>"
        );
        assert_eq!(
            redact("@label=ircx-1 PRIVMSG #ircx :identify yourself"),
            "@label=ircx-1 PRIVMSG #ircx :identify yourself"
        );
    }

    /// `echo-message` sends the reader's own line back, password and all.
    #[test]
    fn takes_out_credentials_the_server_echoes() {
        assert_eq!(
            redact_echo("@label=ircx-1 :syk!~u@host PRIVMSG Serv :nick identify hunter2"),
            "@label=ircx-1 :syk!~u@host PRIVMSG Serv :nick identify <credentials>"
        );
        // With `extended-join`, what follows the channel is no key.
        let join = ":syk!~u@host JOIN #ircx syk :Real Name";
        assert_eq!(redact_echo(join), join);
    }

    /// What reaches the raw log from a session, both ways.
    #[cfg(feature = "calls")]
    #[test]
    fn a_session_logs_no_password_it_sends_or_is_echoed() {
        use ircx_ipc::IrcxEvent;

        let logged = |actions: Vec<super::Action>| -> Vec<String> {
            actions
                .into_iter()
                .filter_map(|action| match action {
                    super::Action::Emit(event) => match *event {
                        IrcxEvent::RawLine { line, .. } => Some(line),
                        _ => None,
                    },
                    _ => None,
                })
                .collect()
        };
        let mut session = crate::calls::tests::session();
        session.send_line("@label=a PRIVMSG Serv :nick identify hunter2".into());
        assert_eq!(
            logged(session.drain()),
            ["@label=a PRIVMSG Serv :nick identify <credentials>"]
        );
        assert_eq!(
            logged(session.on_line("@label=a :me!~u@host PRIVMSG Serv :nick identify hunter2")),
            ["@label=a :me!~u@host PRIVMSG Serv :nick identify <credentials>"]
        );
        // Somebody else's message is only a message.
        let theirs = ":alice!~u@host PRIVMSG me :register for the trip";
        assert_eq!(logged(session.on_line(theirs)), [theirs]);
    }

    /// What is drawn is also what the archive keeps.
    #[cfg(feature = "calls")]
    #[test]
    fn a_conversation_holds_no_password_told_to_a_service() {
        use ircx_ipc::{ChatMessage, IrcxEvent};

        fn drawn(actions: Vec<super::Action>) -> Vec<ChatMessage> {
            let mut messages = Vec::new();
            for action in actions {
                if let super::Action::Emit(event) = action {
                    match *event {
                        IrcxEvent::MessagesAppended { messages: more, .. } => messages.extend(more),
                        IrcxEvent::MessageUpdated { message } => messages.push(*message),
                        _ => {}
                    }
                }
            }
            messages
        }

        for caps in ["echo-message", "echo-message labeled-response"] {
            for (target, said, shown) in [
                (
                    "Serv",
                    "nick identify hunter2",
                    "nick identify <credentials>",
                ),
                ("NickServ", "identify hunter2", "identify <credentials>"),
                (
                    "Q@CServe.quakenet.org",
                    "AUTH me hunter2",
                    "AUTH <credentials>",
                ),
                ("alice", "register for the trip", "register for the trip"),
                ("ChanServ", "register #ircx", "register #ircx"),
            ] {
                let mut session = crate::calls::tests::session();
                session.caps.record_available(caps);
                session.caps.ack(caps);

                session.dispatch("#ircx", &format!("/msg {target} {said}"), None);
                let actions = session.drain();
                let sent = actions
                    .iter()
                    .find_map(|action| match action {
                        super::Action::Send { line, .. } => Some(line.clone()),
                        _ => None,
                    })
                    .expect("a line on the wire");
                assert!(sent.ends_with(said), "the service gets it whole: {sent}");
                let copies = drawn(actions);
                assert_eq!(copies.len(), 1);
                assert_eq!(copies[0].text, shown);

                let (tags, body) = super::split_head(&sent);
                let echoed = drawn(session.on_line(&format!("{tags}:me!~u@host {body}")));
                assert_eq!(echoed.len(), 1, "{caps} {target}");
                assert_eq!(echoed[0].id, copies[0].id, "the echo is the same message");
                assert_eq!(echoed[0].text, shown);
                assert!(echoed[0].raw.ends_with(shown));

                // Sent from another client, so nothing here was waiting for it.
                let elsewhere = drawn(session.on_line(&format!(":me!~u@host {body}")));
                assert_eq!(elsewhere.len(), 1);
                assert_eq!(elsewhere[0].text, shown);
                assert!(elsewhere[0].raw.ends_with(shown));
            }
        }
    }
}
