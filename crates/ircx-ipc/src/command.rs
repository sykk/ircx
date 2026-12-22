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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct DraftTarget {
    pub network: NetworkId,
    pub target: TargetName,
}

/// The permissions a plugin can ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "kebab-case")]
pub enum PluginPermission {
    ReadMessages,
    SendMessages,
    AddCommands,
    StoreLocalData,
    AccessChannels,
    NetworkRequests,
    RenderContent,
    AnnotateMessages,
    RaiseNotifications,
    UseSecrets,
    AddActions,
    ReadPickedFiles,
    TransformOutgoing,
}

/// A permission and the plain terms the install dialogue shows for it.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct PluginPermissionInfo {
    pub permission: PluginPermission,
    pub summary: String,
}

/// A permission set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct PluginGrants {
    pub permissions: Vec<PluginPermission>,
    /// Conversations `read-messages` and `send-messages` reach.
    pub channels: Vec<String>,
    /// Hosts `network-requests` may reach.
    pub hosts: Vec<String>,
}

/// A slash command a plugin adds, as declared in its manifest.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct PluginCommand {
    pub name: String,
    pub summary: String,
}

/// An installed plugin: what it declared about itself, and what the user
/// allowed it.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct InstalledPlugin {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub commands: Vec<PluginCommand>,
    /// What the manifest asks for.
    pub requests: PluginGrants,
    /// What the user allowed, which may be less.
    pub grants: PluginGrants,
    /// A JavaScript plugin from an earlier ircx.
    pub needs_update: bool,
    /// The fields its manifest declares, in its order, with what the user
    /// entered.
    pub settings: Vec<PluginSetting>,
}

/// A button a plugin adds beside the composer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct ComposerAction {
    pub plugin: String,
    /// The plugin's own name, for the tooltip: two plugins may both offer
    /// "Upload", and the reader should know whose code they are about to run.
    pub plugin_name: String,
    pub id: String,
    pub label: String,
    /// Whether pressing it asks for files first.
    pub picks_files: bool,
    /// The glyph it is drawn with instead of its label, which is then the
    /// tooltip.
    pub icon: Option<PluginActionIcon>,
}

/// The glyphs a plugin's button may be drawn with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "kebab-case")]
pub enum PluginActionIcon {
    Paperclip,
    Upload,
    Image,
    Link,
    Code,
    Smile,
    Clock,
}

/// The kinds of field a plugin may declare.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "kebab-case")]
pub enum PluginSettingKind {
    Text,
    /// A password, token or key.
    Secret,
    Toggle,
    Select,
    Number,
}

/// One choice of a `select` field.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct PluginSettingOption {
    pub value: String,
    pub label: String,
}

/// One field of a plugin's settings, and what it holds now.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct PluginSetting {
    pub key: String,
    pub label: String,
    /// A line under the field.
    pub help: String,
    pub kind: PluginSettingKind,
    /// A `select` field's choices; empty for every other kind.
    pub options: Vec<PluginSettingOption>,
    /// A `number` field's range.
    pub min: Option<f64>,
    pub max: Option<f64>,
    /// What the plugin reads when nothing is entered, as text: `true` or
    /// `false` for a toggle.
    pub default: Option<String>,
    /// What the user entered, as text.
    pub value: Option<String>,
    /// Whether the field holds something the user entered.
    pub is_set: bool,
    /// A `text` field holding an address the plugin may send requests to.
    pub reaches: bool,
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
