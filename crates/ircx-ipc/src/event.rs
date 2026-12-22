use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::model::{
    Call, Channel, ChannelListing, ChatMessage, ConnectionStatus, Member, Network,
    PluginRequestProgress, Query, SaslStatus, Transfer,
};
use crate::{NetworkId, TargetName};

pub const EVENT_CHANNEL: &str = "ircx://event";

/// Themes are files on disk, not IRC, so they get their own channel rather than
/// a variant the reducer would have to carry.
pub const THEMES_CHANNEL: &str = "ircx://themes";

/// One channel for every backend push, so the frontend reducer stays a single
/// exhaustive match and ordering holds across kinds.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "type"
)]
pub enum IrcxEvent {
    NetworkUpdated {
        network: Network,
    },
    NetworkRemoved {
        network: NetworkId,
    },
    ConnectionChanged {
        network: NetworkId,
        status: ConnectionStatus,
    },
    SaslChanged {
        network: NetworkId,
        status: SaslStatus,
    },
    /// Sent once per registration and again on `CAP NEW` / `CAP DEL`.
    CapsChanged {
        network: NetworkId,
        enabled: Vec<String>,
    },
    /// Batched: history backfill would otherwise emit thousands of events.
    MessagesAppended {
        network: NetworkId,
        target: TargetName,
        messages: Vec<ChatMessage>,
        answers: Option<String>,
    },
    /// Delivery confirmed by echo, or a preview finished loading.
    MessageUpdated {
        message: Box<ChatMessage>,
    },
    ChannelUpdated {
        channel: Channel,
    },
    ChannelRemoved {
        network: NetworkId,
        name: TargetName,
    },
    QueryUpdated {
        query: Query,
    },
    ReadMarkerUpdated {
        network: NetworkId,
        target: TargetName,
        timestamp: String,
    },
    /// A query the user closed.
    QueryRemoved {
        network: NetworkId,
        nick: TargetName,
    },
    /// The person a query is with changed their nick.
    QueryRenamed {
        network: NetworkId,
        from: TargetName,
        to: TargetName,
    },
    /// A `LIST` that finished, whole.
    ChannelsListed {
        network: NetworkId,
        channels: Vec<ChannelListing>,
        /// True when the server sent more than ircx would hold, so the list is
        /// the beginning of one rather than all of it.
        truncated: bool,
    },
    MembersReplaced {
        network: NetworkId,
        channel: TargetName,
        members: Vec<Member>,
    },
    MemberUpdated {
        network: NetworkId,
        channel: TargetName,
        member: Member,
    },
    MemberRemoved {
        network: NetworkId,
        channel: TargetName,
        nick: String,
    },
    /// Who is ignored on this network, in full rather than as a delta.
    IgnoredChanged {
        network: NetworkId,
        nicks: Vec<String>,
    },
    /// The frontend expires these on its own timer; no stop is sent per start.
    TypingChanged {
        network: NetworkId,
        target: TargetName,
        nick: String,
        active: bool,
    },
    /// One person reacting to one message, or taking that reaction back.
    MessageRedacted {
        network: NetworkId,
        target: TargetName,
        /// The `msgid` the redaction named.
        message: String,
        /// The nick that asked for it, which is not always the author.
        by: String,
    },
    ReactionChanged {
        network: NetworkId,
        target: TargetName,
        /// The `msgid` the reaction named.
        message: String,
        nick: String,
        emoji: String,
        /// `false` when the tag was `+draft/unreact`.
        active: bool,
    },
    /// A plugin's note about a message that arrived.
    MessageAnnotated {
        network: NetworkId,
        target: TargetName,
        /// The id of the message the note is about.
        message: String,
        /// Which plugin said it.
        plugin: String,
        text: String,
    },
    /// A rule thought a message worth interrupting the user for.
    MessageRaised {
        network: NetworkId,
        target: TargetName,
        /// The id of the message that was raised.
        message: String,
        /// Which rule raised it, so a reader can tell why a conversation went
        /// loud without a word of it naming them.
        plugin: String,
    },
    /// A request a plugin started, as far as it has got.
    PluginRequestUpdated {
        network: NetworkId,
        request: PluginRequestProgress,
    },
    /// A call that started ringing, moved on, or ended.
    CallUpdated {
        call: Box<Call>,
    },
    /// A file transfer that started, moved, or stopped.
    TransferUpdated {
        transfer: Box<Transfer>,
    },
    LagChanged {
        network: NetworkId,
        lag_ms: u32,
    },
    RawLine {
        network: NetworkId,
        outgoing: bool,
        line: String,
    },
    /// `text` is written for a human; `detail` carries protocol specifics.
    Notice {
        network: Option<NetworkId>,
        severity: Severity,
        text: String,
        detail: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum Severity {
    Info,
    Warning,
    Error,
}
