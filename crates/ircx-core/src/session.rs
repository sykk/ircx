use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Instant;

use ircx_ipc::{
    Channel, ChannelListing, ChatMessage, ConnectionStatus, Delivery, IrcxEvent, Member,
    MessageKind, MessageSource, Network, NetworkConfig, NetworkId, Query, SaslMechanism,
    SaslStatus, Sender, Severity, TargetName, Topic,
};
use ircx_net::TlsInfo;
use ircx_plugin::ArrivedMessage;
use ircx_proto::{Command, Message, MessageBuilder, Prefix};
use ircx_store::OpenTarget;
use time::OffsetDateTime;
use tracing::debug;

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
mod modes;
mod negotiation;
mod outgoing;
mod presence;
mod replies;
mod views;

/// The network's own tab: connection notes, MOTD, WHOIS output, anything the
/// server said that was not about a channel.
pub const SERVER_TARGET: &str = "*";

/// How many channels a `LIST` may leave in memory. Libera answers with about
/// twenty-two thousand; the cap is here because the count comes from the server
/// and a hostile one could stream without end.
const MAX_LISTING: usize = 50_000;

/// Who decided this client is away. The distinction is the whole of what
/// makes an idle timer safe to run: it may only take back what it said itself.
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
    /// The user is in this conversation. Kept across restarts so the next
    /// launch reopens it.
    Remember(OpenTarget),
    /// The user left this conversation or closed it; drop it from that set.
    Forget(TargetName),
    /// Ask the notification rules about these messages. Pushed after the
    /// `Emit` that draws them, because a rule runs on arrival rather than on
    /// draw and nothing waits for one.
    ///
    /// The batch is built here rather than by the caller because deciding who
    /// is worth asking needs the user's own nick, which is session state.
    Notify {
        target: TargetName,
        messages: Vec<ArrivedMessage>,
    },
    /// The answer to one reader's `page_back` arrived. `more` is whether the
    /// page came back full, which is the server saying there is another behind
    /// it; the messages themselves went out as `MessagesAppended` and are
    /// already drawn and archived by the time this is read.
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
    /// carrying anything. Drop it and reconnect; `reason` is what the user is
    /// told the connection ended for.
    Stalled {
        reason: String,
    },
    /// Remember the key a channel is joined with, or forget it. `None` is the
    /// forgetting, and is what an ordinary join sends.
    ///
    /// The session has already applied it — this is durability, so the first
    /// connection of the next run can ask for a `+k` channel the way this one
    /// learned to.
    ChannelKey {
        channel: String,
        key: Option<String>,
    },
    /// Write an ignore down, or take it away.
    ///
    /// The session has already applied it — this is durability, so the next
    /// launch starts out not hearing from them either. A rename is two of
    /// these, the old name and the new one, in one drain.
    Ignore {
        nick: String,
        ignored: bool,
    },
    Watch {
        nick: String,
        watched: bool,
    },
    /// The real name the server accepted. The session registers with it again
    /// on its own; this is durability, so the next launch does too.
    Realname {
        text: String,
    },
    /// Open the connection this transfer needs and move the file. Everything
    /// the task layer has to decide is settled in here; what it reports back
    /// are the port it opened, how far it has got, and how it ended.
    #[cfg(feature = "dcc")]
    RunTransfer(Box<TransferJob>),
    /// Stop a transfer's task wherever it got to. What is on disk stays there,
    /// which is what a later resume is built on.
    #[cfg(feature = "dcc")]
    StopTransfer {
        id: String,
    },
    /// A resume this client agreed to, for a job already waiting to send. It
    /// arrives before the connection does, because the other side dials only
    /// after reading the agreement.
    #[cfg(feature = "dcc")]
    ResumeTransferAt {
        id: String,
        from: u64,
    },
    /// Close the connection and stop retrying. Whatever explains it has
    /// already been emitted.
    Close,
}

/// A conversation that was open when the app last ran, and where its record
/// left off. The timestamp is what separates coming back to a conversation from
/// meeting one: everything after it was missed rather than never seen.
#[derive(Debug, Clone)]
pub struct Restored {
    pub target: OpenTarget,
    pub newest: Option<String>,
    /// The key this channel was last joined with, where the keyring still has
    /// one. `None` for a query, which has no such thing.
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
    /// What is said on the way out when nothing else is. `dispatch.rs` reads
    /// all three.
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
    /// The user asked to be in here and has not left. Survives a reconnect,
    /// which `joined` cannot: it is what the next registration rejoins.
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
    /// Nothing went out and nothing will: a server that granted neither
    /// capability, one that said it would answer with nothing, or a message
    /// whose timestamp will not parse. There is no more to reach, which for
    /// every one of those is what it means here.
    Refused,
    /// Nothing went out because the conversation's own first page is already
    /// coming. That page is behind what the reader holds — it is the whole of
    /// what they hold — so asking again would fetch it twice. Whether anything
    /// is behind *it* is not known yet, and the reader is told there may be:
    /// the alternative is a pane that says the history has run out on the
    /// evidence of a request it declined to make.
    Deferred,
}

/// How far one conversation's gap fill has got, and which way it is walking.
///
/// The walk runs forward from the archive's watermark until half the budget is
/// spent, then turns round and works back from now. `frontier` is what it
/// fetched last on the way out: a page whose oldest message is no newer than
/// that has met the forward half, and there is no hole between them. #520.
#[derive(Debug, Default)]
pub(crate) struct GapFill {
    pages: u32,
    /// `None` while the walk is still going forward.
    frontier: Option<String>,
}

/// The two ends of a page of a gap, which is what decides the next request:
/// walking forward carries on from the newest of it, walking back from the
/// oldest.
///
/// A msgid beside each because `AFTER` and `BEFORE` are both exclusive and a
/// millisecond is not a unique key, so a timestamp steps over everything
/// sharing it. #253.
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
    /// The `label` of the request this batch answers, where the server sent one.
    /// It is how a page a reader is waiting for is told from a gap fill of the
    /// same conversation.
    pub(crate) label: Option<String>,
    /// The conversation the batch names, taken from its own parameter rather
    /// than from what arrives inside it. A `chathistory` batch that answers
    /// with nothing still says which conversation it answered for, and that is
    /// the one case where the messages cannot say it.
    pub(crate) target: Option<String>,
    pub(crate) messages: Vec<ChatMessage>,
}

#[derive(Debug)]
struct PendingSend {
    /// What the transport calls the line this message went out on. It is how a
    /// write is matched back when there is no label to match on, which is every
    /// server without `labeled-response`.
    ticket: u64,
    label: Option<String>,
    message: ChatMessage,
}

pub struct SessionState {
    pub(crate) config: SessionConfig,
    pub(crate) isupport: ISupport,
    pub(crate) caps: Caps,
    pub(crate) nick: String,
    /// What raises a conversation beside the nick. Read from the store when the
    /// session starts and replaced whenever the settings window writes it, so a
    /// word added mid-conversation counts from the next line rather than from
    /// the next launch.
    pub(crate) highlight_words: Vec<String>,
    /// Whose lines never raise one, whatever they say. The inverse of the words
    /// above and read the same way, so a name added mid-conversation takes
    /// effect on the next line.
    ///
    /// Compared without case and without the network's casemapping: the
    /// frontend answers this question too, for the notification a query would
    /// otherwise raise, and it has no CASEMAPPING to fold with. Two rules that
    /// disagreed about who is hushed would be worse than one that treats
    /// `sykk[m]` and `sykk{m}` as two names — which the reader can write both
    /// of, and which no service nick has ever needed.
    pub(crate) hushed_nicks: Vec<String>,
    /// Conversations that may not interrupt the reader, as the store holds
    /// them: an empty string among them is the whole network.
    ///
    /// Held unfolded and compared through `fold`, because this is seeded before
    /// the connection has said what its CASEMAPPING is — folding on receipt
    /// would settle `#Foo` against the wrong rule for the rest of the session.
    /// The list is a handful of names, so the walk costs nothing worth keeping
    /// a second copy to avoid.
    pub(crate) muted: Vec<TargetName>,
    /// People the reader does not want to hear from, as the store holds them.
    ///
    /// Held unfolded and compared through `fold` for the reason `muted` above
    /// gives: it is seeded before the connection has said what its CASEMAPPING
    /// is, and folding on receipt would settle a nick against the wrong rule
    /// for the rest of the session.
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
    /// Channels whose `NAMES` was asked for by hand, folded. The reply arrives
    /// on a join as well, where it fills the member list and says nothing, so
    /// what tells the two apart is which of them somebody asked for.
    pub(crate) named: HashSet<String>,
    /// Nicks a quiet whois has already gone out for on this connection, asked
    /// or answered. The inspector asks about somebody signed in to nothing as
    /// readily as about somebody it has not heard of, and a server with no
    /// account to report answers with no `330` at all — so without this the
    /// panel asked again every time it was opened on the same person.
    looked_up: HashSet<String>,
    /// Channels a `WHO` is outstanding for, folded. It is what tells this
    /// client's own roster question from a `WHO` somebody typed: replies under
    /// a channel in here fill the member list and go no further, and every
    /// other one is the server answering a person and is drawn as it always
    /// was.
    pending_who: HashSet<String>,
    /// Last status heard for a watched nick. An absent value is the initial
    /// MONITOR reply, which must not announce everybody already online.
    watch_status: HashMap<String, bool>,
    /// Nicks a `WHOWAS` block is open for and has said something about,
    /// folded. It answers two questions: whether a `312` or a `338` is about
    /// somebody gone or somebody here, and whether the end of the block is
    /// speaking for a nickname the server remembered nothing of.
    whowas: HashSet<String>,
    /// Which of a channel's mode lists an entry has arrived under, folded
    /// channel and list. A server sends nothing at all for an empty list, so
    /// its end numeric is the only place that can say it was empty, and this
    /// is how it knows.
    mode_lists_answered: HashSet<(String, ModeList)>,
    pub(crate) batches: HashMap<String, BatchState>,
    pub(crate) actions: Vec<Action>,
    pub(crate) registered: bool,
    status: ConnectionStatus,
    sasl: SaslStatus,
    /// The SCRAM exchange in flight, and whatever of a challenge has arrived so
    /// far. Only SCRAM needs either: the other mechanisms answer in one
    /// message and have nothing to remember.
    scram: Option<scram::Scram>,
    challenge: String,
    cap_ended: bool,
    sts_verified_transport: bool,
    sts_upgrade_port: Option<u16>,
    nick_attempt: usize,
    pending: Vec<PendingSend>,
    /// Numbers every line handed to the transport. Never reset: a ticket from
    /// a connection that has ended must not name a line on the next one.
    next_ticket: u64,
    /// The highest ticket the transport has reported writing.
    written: u64,
    next_label: u64,
    /// Whether this client has told the server it is away, and who decided
    /// it. Only what the idle timer said does the idle timer take back: an
    /// away the reader typed outlives their keyboard going quiet.
    away: Option<AwaySource>,
    /// The last thing the window said about whether the reader is at it.
    ///
    /// Kept across a reconnect, unlike `away`. A keyboard does not know a
    /// socket dropped, so nothing would report it again, and a reader who
    /// walked away before the reconnect would come back present without having
    /// come back.
    idle: bool,
    ping: Option<(String, Instant)>,
    /// When a line last arrived from the server, which is what `keepalive`
    /// judges the connection by. A line is the far end talking whatever it
    /// says, so a server whose `PONG` this client cannot match against a token
    /// is still audibly there.
    last_heard: Instant,
    lag_ms: Option<u32>,
    /// Collected between `321` and `323`. A `LIST` is answered with one reply
    /// per channel and a network has tens of thousands, so they are gathered
    /// and sent once rather than becoming an event and a console line each.
    listing: Vec<ChannelListing>,
    /// Where each conversation's record left off, folded target to timestamp:
    /// seeded from the archive at restore and moved on by every message that
    /// arrives. It is what a `CHATHISTORY` request asks for everything after.
    pub(crate) archived: HashMap<String, String>,
    pub(crate) read_markers: HashMap<String, OffsetDateTime>,
    pub(crate) unread_at: HashMap<String, Vec<UnreadAt>>,
    /// The near side of "while I was away": where this client's record left off
    /// the last time it had a connection.
    ///
    /// Separate from `archived`, which every arriving message moves — including
    /// the server's own welcome, which lands in the console before anything asks
    /// what was missed and would otherwise make the gap a millisecond wide.
    /// Nothing a live connection does may move it.
    ///
    /// It is taken twice: before the first socket is opened, and again when a
    /// connection ends. A reconnect is the same question as a relaunch with a
    /// smaller gap, and leaving this at the launch value asked every reconnect
    /// for the whole session — a window that only grows, against a `TARGETS`
    /// limit that does not. #246.
    away_since: Option<String>,
    /// Conversations with an outstanding gap request, and how far each has got.
    /// A page that arrives full has more behind it; what comes back was missed
    /// rather than merely never seen, which is the whole of the difference to
    /// the unread count.
    pub(crate) gap_fills: HashMap<String, GapFill>,
    /// The page-back requests still waiting for a batch, by the label that will
    /// name the answer. Labels rather than conversations, because two panes on
    /// one channel can be scrolled back at once and each is waiting for its own
    /// answer — and one pane can have two outstanding, having given up on the
    /// first and asked again (#540).
    ///
    /// The value is what the reader called the ask. It means nothing here; it
    /// goes back out on the batch that answers, which is the only place the two
    /// can be told apart.
    pub(crate) page_backs: HashMap<String, String>,
    /// Labels the typing notifications this client sent on its own went out
    /// under, so an answer to one can be told from an answer to something the
    /// reader said (#591).
    ///
    /// A few, and the oldest goes when a newer one arrives: one notification is
    /// outstanding per conversation at a time and its answer comes within a
    /// round trip, so this holds enough for several conversations at once and
    /// nothing for a server that never answers.
    typing_labels: VecDeque<String>,
    /// The password and email a guided registration was given. A service or a
    /// `REGISTER` reply may echo either one, so they are removed before the raw
    /// line is emitted or parsed into a message.
    pub(crate) registration_secrets: Option<(String, String)>,
    /// The key each channel was last asked to be joined with, folded.
    ///
    /// Its own map rather than a field on `ChannelState`, because the key is
    /// known when the join is *asked for* and the channel state does not exist
    /// until the server answers. Creating one to hold it drew a channel in the
    /// sidebar for every join the server then refused.
    ///
    /// Held for the session, for `rejoin`'s reason: a dropped socket is not the
    /// user leaving, and a `+k` channel rejoined without its key is one the
    /// reconnect quietly loses. `Action::ChannelKey` carries it to the keyring
    /// beside the network's own password — not to the archive, which is not
    /// where this client keeps secrets — and `restore` reads it back, so the
    /// first connection of the next run asks the way this one learned to.
    pub(crate) channel_keys: HashMap<String, String>,
    /// Conversations whose first page of history has been asked for and not
    /// answered yet, folded.
    ///
    /// A join asks for the most recent page, and until it comes back the only
    /// thing a pane holds is what this client wrote on the way in — its own
    /// join line and the two notices behind it, archived within the same
    /// second. A reader's pane reads those back, finds a page shorter than
    /// one, and asks the server for what is behind the oldest of them: the
    /// most recent page, which is the one already on its way. #486.
    pub(crate) first_pages: HashSet<String>,
    /// Files moving between this session and one other person, oldest first.
    ///
    /// A list rather than a map because a transfer is looked up three ways —
    /// by its own id, by the port a handshake line names, and by the token a
    /// passive offer carries — and a map keyed on one of them would be searched
    /// for the other two anyway. There are never many.
    #[cfg(feature = "dcc")]
    pub(crate) transfers: Vec<TransferRecord>,
    /// Names the next passive offer this client makes. Only has to be unique
    /// among the offers outstanding with one person at one time; a counter is
    /// what every client uses and what their parsers expect.
    #[cfg(feature = "dcc")]
    pub(crate) next_transfer_token: u64,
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
            #[cfg(feature = "dcc")]
            transfers: Vec::new(),
            #[cfg(feature = "dcc")]
            next_transfer_token: 0,
        }
    }

    pub fn network_id(&self) -> &NetworkId {
        &self.config.network
    }

    /// Puts back the conversations the last run had open, before the socket is
    /// dialled, so they are in the sidebar while the network is still
    /// connecting. Channels come back unjoined and marked to rejoin, which is
    /// the path a reconnect already takes.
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
    /// socket is in the clear. Either way the user is told, in the network tab:
    /// a client that lets a network turn certificate verification off owes them
    /// a way to see what they got.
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
        self.reset_connection_state();
        self.set_status(ConnectionStatus::Disconnected);
        self.note(
            SERVER_TARGET,
            MessageKind::Client,
            format!("Disconnected from {} — {reason}", self.network_name()),
        );
        self.drain()
    }

    /// Reports a connection that will not be retried.
    pub fn on_failed(&mut self, message: String) -> Vec<Action> {
        self.reset_connection_state();
        self.note(SERVER_TARGET, MessageKind::Client, message.clone());
        self.set_status(ConnectionStatus::Failed { message });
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
            line: line.clone(),
        });
        match Message::parse(&line) {
            Ok(message) => self.handle(&message),
            // A line we cannot parse is the server's problem, not the user's.
            Err(error) => debug!(%error, line, "dropped an unparseable line"),
        }
        self.drain()
    }

    fn redact_registration(&self, line: &str) -> String {
        let Some((password, email)) = &self.registration_secrets else {
            return line.to_string();
        };
        // An empty needle matches between every pair of characters, and a
        // registration with no email address holds one: `REGISTER` sends `*`
        // where the server does not ask for one.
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
    ///
    /// The test is not whether the last `PING` was answered but whether
    /// anything at all arrived after it went out, so a server with its own idea
    /// of what a `PONG` looks like is not disconnected for talking. Silence
    /// across a whole interval is the far end having forgotten the socket:
    /// nothing else notices until the kernel stops retransmitting, which is a
    /// quarter of an hour of typing into a connection nobody is reading.
    ///
    /// Only once registered, because `ping` is only set once registered. A
    /// connection that hangs before it is a different failure.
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
        let token = format!("ircx{}", self.next_label);
        self.next_label += 1;
        self.ping = Some((token.clone(), Instant::now()));
        self.send_command("PING", &[&token]);
        self.drain()
    }

    /// Replaces the words that raise a conversation beside the nick.
    ///
    /// Counts from the next message rather than backwards over the ones already
    /// here: a badge is a record of what arrived while you were away, and
    /// rewriting it when a word is added would report a channel as having
    /// interrupted you at a time when it did not.
    pub fn set_highlight_words(&mut self, words: Vec<String>) {
        self.highlight_words = words;
    }

    pub fn set_hushed_nicks(&mut self, nicks: Vec<String>) {
        self.hushed_nicks = nicks;
    }

    /// Whether this sender's lines are allowed to interrupt. `text::hushes` is
    /// the rule, and says why it folds the way it does.
    pub(crate) fn is_hushed(&self, nick: &str) -> bool {
        crate::text::hushes(nick, &self.hushed_nicks)
    }

    /// A rule thought something in this conversation worth interrupting the
    /// user for, so the channel goes as loud as it would for their own nick.
    ///
    /// Additive only. A rule is never asked about a message that already
    /// mentions the user, so this cannot double-count one, and there is
    /// nothing it could be asked to take back.
    pub fn raise(&mut self, target: &str) -> Vec<Action> {
        let key = self.fold(target);
        // Mute is applied here rather than by not asking the rule. By now the
        // rule has answered, the archive holds the raise and the message draws
        // the line naming what raised it — which is the record, and a
        // conversation unmuted next week still shows it. What mute takes away
        // is the interruption, and the badge is the whole of that.
        if self.is_muted(&key) {
            return self.drain();
        }
        // A query has no counter to reach, and deliberately none: its badge is
        // already the loud one, because somebody opened a conversation with the
        // reader and nobody else. A rule can raise in one and this will not
        // move. What the raise leaves there is the archive row and the line
        // under the message.
        if let Some(channel) = self.channels.get_mut(&key) {
            channel.highlights += 1;
            self.emit_channel(&key);
        }
        self.drain()
    }

    /// Whether this conversation may interrupt the reader. `key` is folded, as
    /// every caller of this already holds one.
    pub(crate) fn is_muted(&self, key: &str) -> bool {
        self.muted
            .iter()
            .any(|muted| muted.is_empty() || self.fold(muted) == key)
    }

    /// Replaces what is muted, and says so about every conversation on the
    /// screen.
    ///
    /// All of them rather than the ones that changed: the mark in the sidebar
    /// is drawn from the conversation, and working out which rows moved costs
    /// more than re-stating a list somebody is looking at.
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
    ///
    /// The nick is raw, because every caller holds one off the wire rather
    /// than a folded key.
    pub(crate) fn is_ignored(&self, nick: &str) -> bool {
        let folded = self.fold(nick);
        self.ignored.iter().any(|name| self.fold(name) == folded)
    }

    /// Replaces who is ignored: the whole set, as the store holds it.
    ///
    /// This is the connect-time seed and the answer to a change made from the
    /// settings window. What `/ignore` does is below, and applies to the next
    /// line rather than to the next round trip.
    pub fn set_ignored(&mut self, ignored: Vec<String>) -> Vec<Action> {
        self.ignored = ignored;
        self.say_who_is_ignored();
        self.drain()
    }

    /// Starts or stops ignoring one person, from the composer or a rename.
    ///
    /// The set moves here and the store is told afterwards, so the very next
    /// line from them is already gone. Nothing is emitted about the messages
    /// this silences: they were never drawn, and there is no row to take back.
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
        self.say_who_is_ignored();
        self.actions.push(Action::Ignore {
            nick: nick.to_string(),
            ignored,
        });
    }

    /// The whole set, every time it moves. It is a handful of names, and a
    /// delta would have to survive the reload a reconnect brings with it.
    fn say_who_is_ignored(&mut self) {
        self.emit(IrcxEvent::IgnoredChanged {
            network: self.config.network.clone(),
            nicks: self.ignored.clone(),
        });
    }

    /// Says that a plugin stopped, in the console and once.
    ///
    /// A hook is dropped for the life of the connection, so the console note is
    /// what the user has left to find hours later: a plugin that has been
    /// switched off otherwise reads as a plugin with nothing to say.
    pub fn plugin_stopped(&mut self, text: String, detail: Option<String>) -> Vec<Action> {
        self.notice(
            Severity::Warning,
            text.clone(),
            detail.as_deref().unwrap_or_default(),
        );
        self.note(SERVER_TARGET, MessageKind::Client, text);
        self.drain()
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
    /// where it changed something. A member is held per channel, so a fact
    /// about the person is a fact in all of them.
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
    ///
    /// The inspector calls this when it is opened on a member whose real name
    /// or account it does not have. That used to be everybody who was already
    /// in the channel when the reader arrived; the `WHO` a join sends answers
    /// for most of them now (#677), and what is left is what that reply could
    /// not carry — a `352` has no account field at all, so on a server with no
    /// `WHOX` this is still the only thing that fills one in; and a server with
    /// no `extended-join` says nothing about anybody who arrives after the
    /// `WHO` has run.
    ///
    /// Once per person per connection. It stays a request the reader caused by
    /// looking, which is the same bargain the preview fetch makes, and a reader
    /// who opens the same panel twice is not two questions.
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
                    "FAIL" | "WARN" | "NOTE" => self.handle_standard_reply(&name, message),
                    _ => debug!(command = name, "no handler for this command"),
                }
            }
            Command::Numeric(code) => self.handle_numeric(*code, message),
        }
    }

    /// An IRCv3 standard reply: the server explaining itself in a sentence
    /// meant for a person, with a machine-readable code beside it.
    ///
    /// ```text
    /// FAIL <command> <code> [<context>...] :<description>
    /// ```
    ///
    /// The description is the only part written for the user, so it is the only
    /// part shown; the command, the code and any context stay in the raw line,
    /// which the detail carries. Dropping these — which is what happened before
    /// this — throws away the one sentence a server wrote to explain itself,
    /// and leaves a command that did nothing with no reason attached.
    fn handle_standard_reply(&mut self, kind: &str, message: &Message) {
        // A refusal is an answer. Without this the reader waits for a batch the
        // server has already said it will not send — `FAIL CHATHISTORY` is what
        // an unknown msgid or a selector it cannot resolve comes back as.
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
    ///
    /// ```text
    /// REGISTER SUCCESS <account> :<description>
    /// REGISTER VERIFICATION_REQUIRED <account> :<description>
    /// VERIFY SUCCESS <account> :<description>
    /// ```
    ///
    /// A refusal arrives as `FAIL REGISTER <code>` and is already answered by
    /// `handle_standard_reply`, which passes on the server's own sentence
    /// because that is the only part written for a user. The same rule holds
    /// here. The one thing added to it is the sentence after a verification,
    /// because what finishes one is a command in this client and the server has
    /// no way to name it.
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

    /// The newest thing any conversation holds, the console included — the
    /// console's last line is a server timestamp too, and at the moment a
    /// connection ends it is the closest thing to when it ended.
    fn newest_held(&self) -> Option<String> {
        self.archived.values().max().cloned()
    }

    fn reset_connection_state(&mut self) {
        self.caps.forget_all();
        self.isupport = ISupport::default();
        self.monitored.clear();
        self.pending_who.clear();
        // A new connection is a new roster, and what the `WHO` on join fills is
        // filled again. What it could not fill is worth one more question.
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
        // the next connection will answer nothing under the old label. Telling
        // them there is no more to reach is wrong by one page and unsticks the
        // pane; leaving it would stop that conversation ever paging again.
        for (label, _) in self.page_backs.drain() {
            self.actions.push(Action::PagedBack { label, more: false });
        }
        // The batches that would have cleared these are among the ones
        // abandoned above, and the next connection rejoins and asks again. Left
        // standing, a first page nobody will answer would decline every reader's
        // ask in that conversation for the rest of the session.
        self.first_pages.clear();
        self.abandon_unwritten();
        self.away = None;
        self.ping = None;
        self.last_heard = Instant::now();
        self.lag_ms = None;
        // A spent exchange left here would swallow the next connection's
        // `AUTHENTICATE +`: the go-ahead reads as the end of an empty
        // challenge, fails the old exchange's verify, and aborts — a network
        // blip became a network that never authenticates again.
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
    ///
    /// IRC compares targets case-insensitively and the casing is display only,
    /// so `nickserv` and `NickServ` are one conversation. Everything below this
    /// point keys on the string — the archive row, the event, the window's
    /// timeline map — so a message filed under the casing it happened to arrive
    /// with becomes a second conversation nobody is reading. #190.
    ///
    /// A target nothing is open for keeps the casing it came with: that is the
    /// first sighting, and it is what the display name is taken from.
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
    ///
    /// `canonical` above does this for a conversation and this does it for
    /// somebody in one, for the same reason: the chip's nick list, the unique
    /// index the archive keeps and the `you` the label is written with all key
    /// on the string, so a reaction filed under the casing it arrived with
    /// becomes a second chip nobody can clear. Your own is the case that shows
    /// it first — `send_react` emits under `self.nick` and the echo that
    /// follows arrives however the server spells it, which is one person on a
    /// chip counted twice.
    ///
    /// A nick nothing here knows keeps the casing it came with, exactly as a
    /// target nothing is open for does.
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

/// `333` carries the time as whole seconds since the epoch. The live path
/// stores RFC 3339 from the `time` tag, so this is what keeps one field in one
/// format.
fn rfc3339(epoch: &str) -> Option<String> {
    let seconds: i64 = epoch.trim().parse().ok()?;
    time::OffsetDateTime::from_unix_timestamp(seconds)
        .ok()?
        .format(&time::format_description::well_known::Rfc3339)
        .ok()
}

/// A date a person can read, for a sentence a person will read. The timeline
/// formats the times it draws in its own gutter; this one is inside prose that
/// core writes, like every other system line.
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

/// How long somebody has been quiet, coarsely. A WHOIS says 477 and means
/// eight minutes; nobody reading it wants the seconds.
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
/// rest — `##ircx q hush!*@* somebody 1787952261`. Taken out, what is left is
/// the shape `367` and its kind arrive in and everything below can read.
///
/// `None` where the letter is not the one expected: the numeric is solanum's,
/// its documentation is its source, and a server using it for some other list
/// is better left saying what it said than relabelled as a quiet.
fn without_mode_letter(params: &[String], letter: char) -> Option<Vec<String>> {
    let named = params.get(1)?;
    if named.len() != 1 || !named.starts_with(letter) {
        return None;
    }
    let mut rest = params.to_vec();
    rest.remove(1);
    Some(rest)
}

/// One of the lists a channel keeps under a mode: who may not come in, who may
/// come in despite a ban, who needs no invitation, and who may come in without
/// speaking. They arrive in one shape and differ only in what an entry means.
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
            // it. The two would read as the same word for opposite things.
            ModeList::Quiet => format!("cannot speak in {channel}"),
        }
    }

    /// What the end of the list says when nothing came under it. The invite
    /// list keeps its own wording: nobody on it does not mean nobody may join,
    /// only that the channel has granted no standing exemption.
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
///
/// Two phrasings per mode rather than a name and a rule for bending it: the
/// removals are not the additions with a word in front, and writing both out is
/// shorter than the machinery for deriving one from the other.
///
/// A mode with no name here keeps its letter, which is the rule `standing`
/// follows and is still shorter than what it replaces.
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
///
/// Only the letters `PREFIX` gives a standing for reach this, so the fallback
/// is a mode this network names and this client has never heard of. Saying
/// `took +y` is still shorter than the letters it replaces, and still true.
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

/// What somebody tells a service to prove who they are. The verb comes first in
/// every one of these, and everything after it is the secret.
const CREDENTIAL_VERBS: &[&str] = &[
    "identify", "id", "register", "setpass", "ghost", "release", "regain", "login", "auth",
];

/// The raw log is a UI surface, so what is only ever a password does not reach
/// it. Four shapes are.
///
/// `AUTHENTICATE` was here first: its payload is the password in base64.
/// `PASS` and `OPER` are the same case with no argument worth showing.
///
/// A keyed `JOIN` keeps the channel name and drops the key.
///
/// The last is a message to a service — `identify`, `ghost`, `setpass` and the
/// rest. It is redacted only when it is not addressed to a channel, because the
/// wire log exists to show messages and hiding them by sniffing their text is
/// exactly what it should not do. Nobody identifies to a channel; somebody may
/// well type "identify yourself" in one. #269, found when a connect command put
/// a NickServ password in a log that was then pasted into a bug report.
fn redact(line: &str) -> String {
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
    let (verb, secret) = text.split_once(' ')?;
    let known = CREDENTIAL_VERBS
        .iter()
        .any(|candidate| verb.eq_ignore_ascii_case(candidate));
    (known && !secret.is_empty()).then(|| format!("{command} {target} :{verb} <credentials>"))
}

#[cfg(test)]
mod redaction {
    use super::redact;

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
    /// into a bug report. The verb stays, so the log still says what was tried.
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
    /// the thing it must not do. Nobody identifies to a channel.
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
}
