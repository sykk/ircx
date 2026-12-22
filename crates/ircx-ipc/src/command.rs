//! Command parameters and return types.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::model::{Channel, ChatMessage, Network, Query};
use crate::{NetworkId, TargetName};

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct NetworkConfig {
    /// Absent when creating; set when updating an existing network.
    pub id: Option<NetworkId>,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub tls: bool,
    /// Skipping verification is a per-network opt-in for self-signed servers.
    pub tls_verify: bool,
    /// A PEM file holding the certificate to present and the key that signs for
    /// it, which is what SASL EXTERNAL authenticates with.
    pub client_certificate: Option<String>,
    pub nick: String,
    pub alt_nicks: Vec<String>,
    pub username: String,
    pub realname: String,
    pub sasl: Option<SaslConfig>,
    /// Sent verbatim after registration, one command per entry, no leading slash.
    pub connect_commands: Vec<String>,
    pub autojoin: Vec<String>,
    pub auto_connect: bool,
    pub socks5_proxy: Option<String>,
    /// What `/quit`, `/part` and `/away` say when the user gives no reason.
    pub quit_message: Option<String>,
    pub part_message: Option<String>,
    pub away_message: Option<String>,
}

/// The password lives in the OS keyring, keyed by network id; it never crosses
/// this boundary on read.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct SaslConfig {
    pub mechanism: SaslMechanism,
    pub account: String,
    /// Write-only: `Some` when the user sets it, always `None` when read back.
    pub password: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "SCREAMING-KEBAB-CASE")]
pub enum SaslMechanism {
    Plain,
    External,
    /// The password is never sent: each side proves it knows it, over four
    /// messages rather than one.
    #[serde(rename = "SCRAM-SHA-256")]
    ScramSha256,
    #[serde(rename = "SCRAM-SHA-512")]
    ScramSha512,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct HistoryRequest {
    pub network: NetworkId,
    pub target: TargetName,
    /// RFC 3339.
    pub before: Option<String>,
    /// That message's id, which is what tells the page boundary apart from the
    /// messages sharing its millisecond (#619).
    pub before_id: Option<String>,
    pub limit: u32,
}

/// What asking the server for the page behind the archive came back as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum PageBackOutcome {
    More,
    End,
    Waiting,
    Deferred,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct SearchRequest {
    /// What the user typed, taken literally.
    pub query: String,
    pub network: Option<NetworkId>,
    pub target: Option<TargetName>,
    pub sender: Option<String>,
    pub after: Option<String>,
    pub limit: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
/// `snippet` carries FTS5 `<mark>` tags around matches.
pub struct SearchHit {
    pub message: ChatMessage,
    pub note: Option<String>,
    pub snippet: String,
}

/// Result of dispatching composer input.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase", tag = "kind", content = "value")]
pub enum CommandOutcome {
    /// Plain text, sent as PRIVMSG.
    Sent(Box<ChatMessage>),
    /// A slash command ran.
    Handled,
    /// Unknown command or bad arguments, phrased for the user.
    Rejected(String),
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct AppSnapshot {
    pub networks: Vec<Network>,
    pub channels: Vec<Channel>,
    pub queries: Vec<Query>,
    pub drafts: Vec<DraftTarget>,
    /// The newest thing said in each conversation the archive holds, for the
    /// sidebar's preview line until something newer arrives.
    pub last_lines: Vec<ChatMessage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct DraftTarget {
    pub network: NetworkId,
    pub target: TargetName,
}

/// One theme directory, read but not understood: the backend does not parse any
/// of its files.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct ThemeSource {
    /// The directory name.
    pub id: String,
    /// Contents of `theme.json`.
    pub manifest: String,
    /// Contents of `theme.css`.
    pub stylesheet: String,
    /// Contents of `ui.css`, when present.
    #[serde(default)]
    pub ui_stylesheet: String,
}

/// What one conversation is worth, and what the whole archive weighs.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveSummary {
    /// Every message this client has kept, across every network.
    pub messages: u64,
    /// What the database costs on disk, indexes and search included.
    pub bytes: u64,
    /// How long this network keeps messages, in days.
    pub network_days: Option<u32>,
    /// The same for the conversation asked about, when one was.
    pub target_days: Option<u32>,
    /// Whether that override exists at all, which `target_days` cannot say.
    pub target_override: bool,
    /// How many messages the window took when the app last started.
    pub removed_on_launch: u64,
}

/// What an export or a delete applies to.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ArchiveScope {
    /// One conversation, named the way everything else names one.
    Conversation {
        network: NetworkId,
        target: TargetName,
    },
    /// Every conversation kept for one network.
    Network { network: NetworkId },
    /// Every message this client has kept.
    Everything,
}

/// Which optional parts this build of ircx was compiled with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct BuildFeatures {
    /// DCC file transfers.
    pub dcc: bool,
    /// Voice and video calls.
    pub calls: bool,
}
