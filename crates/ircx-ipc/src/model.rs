use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{NetworkId, TargetName};

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    /// IRCv3 `msgid` when the server sends one, otherwise a local UUID.
    pub id: String,
    /// Whether `id` was minted here.
    pub id_is_local: bool,
    pub network: NetworkId,
    pub target: TargetName,
    pub kind: MessageKind,
    pub sender: Sender,
    /// RFC 3339 UTC.
    pub timestamp: String,
    pub timestamp_is_local: bool,
    pub text: String,
    /// Unescaped tag values, kept whole.
    pub tags: Vec<(String, Option<String>)>,
    pub reply_to: Option<String>,
    pub batch: Option<String>,
    pub delivery: Delivery,
    /// Reactions against this message's `msgid`, oldest first.
    #[serde(default)]
    #[ts(as = "Option<Vec<Reaction>>", optional)]
    pub reactions: Vec<Reaction>,
    pub attachments: Vec<Attachment>,
    /// Always `Plaintext` this milestone; the field is the extension point.
    pub encryption: EncryptionState,
    pub raw: String,
    pub source: MessageSource,
    /// Who withdrew this message, if somebody did.
    #[serde(default)]
    #[ts(as = "Option<String>", optional)]
    pub redacted_by: Option<String>,
}

/// One `+draft/react` value and everyone who sent it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Reaction {
    /// The tag's value.
    pub emoji: String,
    /// Oldest first, cased as each reactor's nick was at the time.
    pub nicks: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum MessageKind {
    Privmsg,
    Notice,
    Action,
    Join,
    Part,
    Quit,
    Kick,
    Nick,
    Topic,
    Mode,
    /// Numerics and other server chatter.
    Server,
    /// Client-generated: connection state and command errors.
    Client,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Sender {
    pub nick: String,
    pub user: Option<String>,
    pub host: Option<String>,
    /// Services account.
    pub account: Option<String>,
    pub is_self: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "state",
    content = "detail"
)]
pub enum Delivery {
    Pending,
    /// Written to the socket.
    Sent,
    Delivered,
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum MessageSource {
    Live,
    ServerHistory,
    LocalArchive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum EncryptionState {
    Plaintext,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub url: String,
    pub filename: Option<String>,
    pub mime: Option<String>,
    pub size_bytes: Option<u64>,
    /// `None` until the user asks for it; the client never fetches unprompted.
    pub preview: Option<AttachmentPreview>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentPreview {
    /// `data:` URI, held in memory so it does not outlive the session on disk.
    pub data_uri: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Network {
    pub id: NetworkId,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub tls: bool,
    pub status: ConnectionStatus,
    /// May differ from the configured nick after a collision.
    pub current_nick: Option<String>,
    pub configured_nick: String,
    pub sasl: SaslStatus,
    pub caps_enabled: Vec<String>,
    pub lag_ms: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "state",
    content = "detail"
)]
pub enum ConnectionStatus {
    Disconnected,
    Connecting,
    /// TLS is up, registration still in flight.
    Registering,
    Connected,
    Reconnecting {
        in_seconds: u32,
    },
    /// `message` is written for a human, not a log.
    Failed {
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "state",
    content = "detail"
)]
pub enum SaslStatus {
    NotConfigured,
    InProgress,
    Authenticated {
        account: String,
        /// Set when SASL was refused earlier on this connection and the account
        /// arrived some other way — identifying to NickServ by hand.
        refused: Option<String>,
    },
    Failed {
        message: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Channel {
    pub network: NetworkId,
    pub name: TargetName,
    pub topic: Option<Topic>,
    pub modes: String,
    pub joined: bool,
    pub member_count: u32,
    pub unread: u32,
    pub highlights: u32,
    /// Set by muting this conversation or the network it is on.
    pub muted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Topic {
    pub text: String,
    pub set_by: Option<String>,
    pub set_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Member {
    pub nick: String,
    pub account: Option<String>,
    /// Highest first.
    pub prefixes: Vec<String>,
    /// `None` is here.
    pub away: Option<String>,
    /// What somebody calls themselves.
    pub realname: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Query {
    pub network: NetworkId,
    pub nick: TargetName,
    pub account: Option<String>,
    pub unread: u32,
    pub online: bool,
    /// A query has no loud badge to quieten, so this marks the row and waits
    /// for the desktop notification it will keep away.
    pub muted: bool,
}

/// Something the reader muted, for the settings window's list of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct MutedConversation {
    pub network: NetworkId,
    pub network_name: String,
    /// Empty for the network itself rather than one conversation on it.
    pub target: TargetName,
}

/// Somebody the reader does not want to hear from, for the settings window's
/// list of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct IgnoredPerson {
    pub network: NetworkId,
    pub network_name: String,
    pub nick: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct WatchedPerson {
    pub network: NetworkId,
    pub network_name: String,
    pub nick: String,
}

/// One line of a `LIST` reply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct ChannelListing {
    pub name: TargetName,
    /// What the server said, which nobody verifies and which is a moment old.
    pub users: u32,
    pub topic: String,
}

/// One file moving between this client and one other person, or waiting to.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Transfer {
    pub id: String,
    pub network: NetworkId,
    /// The nick on the other side, cased as they gave it.
    pub peer: String,
    pub direction: TransferDirection,
    /// The name the file travelled under, which for an incoming transfer is
    /// the sender's and is not necessarily the name it landed under.
    pub file: String,
    /// Where the file is on this machine.
    pub path: Option<String>,
    /// What the offer claimed, or the file's own length when sending.
    pub size: u64,
    /// Bytes at this end, counting a part received before a resume.
    pub at: u64,
    pub state: TransferState,
    /// Why it ended badly, written for the user.
    pub failure: Option<String>,
    /// RFC 3339 UTC, when the offer was made or arrived.
    pub started: String,
    /// The row that announced this transfer, by message id, so the conversation
    /// can carry the controls rather than only a sentence about them.
    pub message: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum TransferDirection {
    Incoming,
    Outgoing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum TransferState {
    /// Offered and undecided: an incoming file nobody has accepted, or an
    /// outgoing one nobody has connected for.
    Offered,
    /// Accepted, with the handshake or the connection still in flight.
    Connecting,
    Running,
    Done,
    /// The other side said no, or this end did.
    Declined,
    Cancelled,
    Failed,
}

/// What a transfer needs to know beyond the file itself.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct TransferSettings {
    /// Where accepted files land.
    pub directory: String,
    /// The ports this client opens, first and last.
    pub ports: Option<(u16, u16)>,
    /// The address to put in an offer, for a client that knows its public one.
    pub address: Option<String>,
    /// Whether an offer asks the other side to open the port instead.
    pub passive: bool,
}

/// A voice or video call with one other person, or one being arranged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Call {
    pub id: String,
    pub network: NetworkId,
    /// The nick on the other side, cased as they gave it.
    pub peer: String,
    pub direction: CallDirection,
    /// What the call was started with; the camera can come and go later.
    pub media: CallMedia,
    pub state: CallState,
    /// Why it ended, once `state` is `Ended`.
    pub ended: Option<CallEndReason>,
    /// RFC 3339 UTC, when the ring was sent or arrived.
    pub started: String,
    /// Somebody picked up, whether or not the call then connected. An
    /// incoming call without it was missed.
    pub answered: bool,
    /// RFC 3339 UTC, when media first flowed, for the call's length.
    pub connected: Option<String>,
    /// This end's microphone.
    pub muted: bool,
    /// This end's camera.
    pub camera: bool,
    /// The other end has it on hold. `state` is about this end's own hold.
    pub peer_held: bool,
    /// Somebody is talking into this end's microphone, unless it is muted.
    pub speaking: bool,
    /// The other end is talking.
    pub peer_speaking: bool,
    /// Whether the other end's key is the one the reader compared, once their
    /// handshake has arrived.
    pub trust: Option<CallTrust>,
    /// The code to read to the other end, from both keys, once theirs is known.
    pub code: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum CallDirection {
    Incoming,
    Outgoing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum CallMedia {
    Audio,
    AudioVideo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum CallState {
    /// Rung, and no client on the other side has said it heard.
    Calling,
    /// The other side's client is showing the call to its person.
    Ringing,
    /// Somebody is calling this end and nobody has answered.
    Incoming,
    /// Answered, with the connection still being made.
    Connecting,
    Active,
    /// Connected, with media stopped at one end's request.
    OnHold,
    Ended,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum CallEndReason {
    HungUp,
    Declined,
    /// This person took it on another of their clients.
    Elsewhere,
    /// Nobody answered, which is also what a client without calls produces.
    NoAnswer,
    /// Answered, but no path between the two ends was found.
    Unreachable,
    PeerLeft,
    /// This end's connection to the network went.
    Disconnected,
    /// The other end presented a key other than the one the reader compared,
    /// so the call was refused before anything was sent.
    KeyChanged,
}

/// A channel's voice room, which an op opted the channel into. It may be empty.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct VoiceRoom {
    pub network: NetworkId,
    pub channel: TargetName,
    /// Everyone else in the room, this end left out.
    pub people: Vec<RoomPerson>,
    pub joined: bool,
    pub muted: bool,
    pub deafened: bool,
    /// This end's camera is on in the room.
    pub camera: bool,
    /// Set while a LiveKit server carries the room this end is in.
    pub server: Option<ServerRoom>,
}

/// The LiveKit server an op puts a channel's voice room on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct RoomServer {
    /// `ws://` or `wss://`.
    pub url: String,
    /// The room bot's nick, when it is not the usual one.
    pub bot: Option<String>,
    /// Whether people without an account may join.
    pub guests: bool,
}

/// This end's place in a room a LiveKit server carries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct ServerRoom {
    pub stage: ServerStage,
    /// `false` in a moderated channel without voice: listening only.
    pub may_talk: bool,
    /// In without an account.
    pub guest: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum ServerStage {
    /// Waiting for the channel's room bot to give a token.
    AskingBot,
    Connecting,
    /// In the room, waiting for someone there to pass on its key.
    WaitingForKey,
    /// Holding the room's key: sound and pictures are end-to-end encrypted.
    Encrypted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct RoomPerson {
    pub nick: String,
    pub link: RoomLink,
    pub speaking: bool,
    /// What this person's pictures are marked with, while linked.
    pub video: Option<String>,
    /// Whether their key is the one the reader compared, once their handshake
    /// has arrived.
    pub trust: Option<CallTrust>,
    /// The code to read to them, once their key is known.
    pub code: Option<String>,
    /// In a LiveKit room without an account.
    pub guest: bool,
}

/// This end's link to one person in the room.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum RoomLink {
    /// This end is not in the room.
    None,
    Connecting,
    Connected,
    /// No path to them was found, or they stopped answering.
    Unreachable,
}

/// How calls reach the other side. None of it is per network.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct CallSettings {
    /// A `stun:` or `stuns:` URL. None by default: asking a STUN server tells
    /// it this machine's address on every call.
    pub stun: Option<String>,
    pub turn: Option<TurnServer>,
    /// Offer only relayed candidates, so no peer learns this machine's address.
    /// Needs `turn`.
    pub relay_only: bool,
    /// The microphone's id from `list_audio_devices`, or `None` for the
    /// system's choice. One that has gone is the system's choice too.
    pub input: Option<String>,
    /// The speaker's, the same way.
    pub output: Option<String>,
    /// The camera's id from `list_cameras`, or `None` for the first.
    pub camera: Option<String>,
    /// Whether calls ring, and say when they are held or over.
    pub sounds: bool,
}

impl Default for CallSettings {
    fn default() -> Self {
        Self {
            stun: None,
            turn: None,
            relay_only: false,
            input: None,
            output: None,
            camera: None,
            sounds: true,
        }
    }
}

/// Whether the other side of a call is who the reader confirmed they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum CallTrust {
    /// Their key has never been compared.
    Unverified,
    /// Their key is the one the reader compared a code for.
    Verified,
    /// They presented a key other than the one the reader compared, so
    /// somebody may be in the middle.
    KeyChanged,
}

/// Someone whose call key the reader compared, with the network named.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct VerifiedPerson {
    pub network: NetworkId,
    pub network_name: String,
    pub nick: String,
}

/// When a call may not ring aloud, out of the notification settings the window
/// keeps for itself. What the store holds, mutes and hushed nicks, is not
/// repeated here.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct RingRules {
    pub quiet_hours: Option<QuietHours>,
    pub silenced: Vec<QuietConversation>,
}

/// Local wall-clock times as `22:30`, the start inclusive and the end not. The
/// range may pass midnight.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct QuietHours {
    pub start: String,
    pub end: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct QuietConversation {
    pub network: NetworkId,
    pub target: TargetName,
}

/// A microphone, a speaker or a camera a call can use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct MediaDevice {
    /// Stable across runs, for the settings to keep.
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct AudioDevices {
    pub inputs: Vec<MediaDevice>,
    pub outputs: Vec<MediaDevice>,
}

/// A relay for calls that cannot connect directly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct TurnServer {
    /// A `turn:` or `turns:` URL.
    pub url: String,
    pub username: String,
    /// Write-only: `Some` when the user sets it, always `None` when read back.
    pub password: Option<String>,
}

/// What the status icon does, and whether there is one to do it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct TraySettings {
    /// Whether the close button hides the window instead of ending the session.
    pub close_to_tray: bool,
    /// Whether the desktop gave this client a status icon.
    pub available: bool,
}
