//! Command parameters and return types.
//!
//! The `#[tauri::command]` handlers themselves live in `src-tauri`. Their
//! signatures, which the frontend binds against:
//!
//! ```text
//! get_snapshot()                              -> AppSnapshot
//! list_network_configs()                      -> Vec<NetworkConfig>
//! save_network(config: NetworkConfig)         -> NetworkId
//! register_account(network, account, password, email)
//!                                             -> ()
//! remove_network(network: NetworkId)          -> ()
//! connect_network(network: NetworkId)         -> ()
//! disconnect_network(network, quit_message)   -> ()
//! join_channel(network, channel, key)         -> ()
//! open_query(network, nick)                   -> Query
//! close_target(network, target)               -> ()
//! submit_input(network, target, input, reply_to) -> CommandOutcome
//! list_members(network, channel)              -> Vec<Member>
//! look_up_member(network, nick)              -> ()
//! load_history(req: HistoryRequest)           -> Vec<ChatMessage>
//! search_history(req: SearchRequest)          -> Vec<SearchHit>
//! mark_read(network, target)                  -> ()
//! set_typing(network, target, active)         -> ()
//! load_preview(url)                           -> Attachment
//! offer_file(network, target, path)           -> Transfer
//! accept_transfer(network, id, path)          -> ()
//! decline_transfer(network, id)               -> ()
//! cancel_transfer(network, id)                -> ()
//! list_transfers()                            -> Vec<Transfer>
//! transfer_settings()                         -> TransferSettings
//! set_transfer_settings(settings)             -> ()
//! get_draft(network, target)                  -> Option<String>
//! set_draft(network, target, text)            -> ()
//! list_themes()                               -> Vec<ThemeSource>
//! list_plugins()                              -> Vec<InstalledPlugin>
//! plugin_permissions()                        -> Vec<PluginPermissionInfo>
//! install_plugin(source: String)              -> InstalledPlugin
//! set_plugin_grants(plugin, grants)           -> InstalledPlugin
//! remove_plugin(plugin: String)               -> ()
//! set_plugin_setting(plugin, key, value)      -> ()
//! plugin_actions()                            -> Vec<ComposerAction>
//! press_plugin_action(network, target, plugin, action, files) -> ()
//! cancel_plugin_request(network, id)          -> ()
//! archive_summary(network, target)            -> ArchiveSummary
//! set_retention(network, target, days)        -> ()
//! highlight_words()                           -> Vec<String>
//! set_highlight_words(words: Vec<String>)     -> ()
//! muted_conversations()                       -> Vec<MutedConversation>
//! set_muted(network, target, muted)           -> ()
//! ignored_people()                            -> Vec<IgnoredPerson>
//! set_ignored(network, nick, ignored)         -> ()
//! watched_people()                            -> Vec<WatchedPerson>
//! set_watched(network, nick, watched)         -> ()
//! export_archive(scope, path)                 -> u64
//! export_profile(path, contents)               -> u64
//! read_profile(path)                           -> String
//! delete_archive(scope)                       -> ()
//! ```
//!
//! Every handler returns `Result<T, String>`; the error string is user-facing.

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
    /// it, which is what SASL EXTERNAL authenticates with. A path rather than
    /// the material: the file is the one thing the user already has, and a copy
    /// in the keyring would be a second secret to keep in step with the first.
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
    ///
    /// Per network rather than per client because the other three fields that
    /// describe who is signing off — nick, username, realname — already are,
    /// and the reason you leave a work network is not the reason you leave a
    /// project one.
    ///
    /// `None` is silence for the first two: `QUIT` and `PART` carry no
    /// trailing parameter and the server writes whatever it writes. Away
    /// cannot be silent, because `AWAY` with nothing after it is how a client
    /// says it is back, so an unset one falls back to a plain `Away`.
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
    /// messages rather than one. `crates/ircx-core/src/scram.rs`.
    ///
    /// Named rather than derived: the case convention would spell it
    /// `SCRAM-SHA512`, and the mechanism's name — the one on the wire and in
    /// the server's advertised list — has the second hyphen.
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
    /// RFC 3339. Pages backwards from the oldest message already shown.
    pub before: Option<String>,
    /// That message's id, which is what tells the page boundary apart from
    /// the messages sharing its millisecond (#619). A timestamp alone cannot:
    /// a channel can say a dozen things inside one, and the archive orders
    /// them by rowid afterwards. Optional because a caller need not be paging
    /// from a message the archive holds — a page asked for from a line still
    /// on its way to disk names an id no row has, and the answer is the one
    /// the timestamp alone gives.
    pub before_id: Option<String>,
    pub limit: u32,
}

/// What asking the server for the page behind the archive came back as.
///
/// `More` and `End` are the server's answer, and what separates them is whether
/// another page may be behind the one just asked for. `Waiting` is not an
/// answer at all: the request is still out and its page may still arrive, which
/// is why it is an outcome here rather than an error. The messages themselves
/// arrive as their own event in every case, so none of these carries them.
///
/// `Deferred` is not an answer either, and is the one that had to be told apart
/// from `More` (#522). Nothing goes out on the wire for it: the conversation's
/// own first page is already coming and is what was being asked for. So a
/// reader who is told `More` has had a question about what is behind their
/// window answered, and one told `Deferred` has not asked it yet — which
/// decides what the batch landing afterwards is allowed to mean. Flattened into
/// `More`, a page carrying nothing new could not be read either as "the server
/// has nothing behind this" or as "the first page arrived and said nothing
/// about what is behind it", and the client had to guess. It guessed the same
/// way for both and wedged on one of them.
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
    /// What the user typed, taken literally. Words are ANDed; punctuation and
    /// FTS5 operators are searched for rather than obeyed.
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
    /// Plain text, sent as PRIVMSG. Carries the optimistic local copy. Boxed so
    /// the enum is not the size of its largest variant; serialises unchanged.
    Sent(Box<ChatMessage>),
    /// A slash command ran. Anything it had to show the user was appended to
    /// the target it was run in, so there is nothing to return.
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

/// The permissions a plugin can ask for. Spelled as the manifest spells
/// them, so a name here and a name in a `plugin.json` are the same string.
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

/// A permission and the plain terms the install dialogue shows for it. Sent
/// from the backend rather than written into the frontend, so the wording has
/// one home: `Permission::summary` in `ircx-plugin`.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct PluginPermissionInfo {
    pub permission: PluginPermission,
    pub summary: String,
}

/// A permission set. The same shape is both what a plugin asks for and what the
/// user allowed, so the dialogue can show one against the other.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct PluginGrants {
    pub permissions: Vec<PluginPermission>,
    /// Conversations `read-messages` and `send-messages` reach. `*` is all of
    /// them and is a choice the user makes explicitly.
    pub channels: Vec<String>,
    /// Hosts `network-requests` may reach. Matched exactly; no wildcard.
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
/// allowed it. Nothing here says whether it is running — a plugin's thread
/// starts on its first call and that is not the user's concern.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct InstalledPlugin {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub commands: Vec<PluginCommand>,
    /// What the manifest asks for. Nothing outside this can be granted.
    pub requests: PluginGrants,
    /// What the user allowed, which may be less. Empty until they say
    /// otherwise: installing a plugin grants it nothing.
    pub grants: PluginGrants,
    /// A JavaScript plugin from an earlier ircx. It is kept, with its grants
    /// and data, and never runs until it is replaced by one built for
    /// WebAssembly.
    pub needs_update: bool,
    /// The fields its manifest declares, in its order, with what the user
    /// entered. Empty for a plugin with nothing to set.
    pub settings: Vec<PluginSetting>,
}

/// A button a plugin adds beside the composer. The composer draws it; the
/// plugin only names it.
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
    /// tooltip. `None` draws the label.
    pub icon: Option<PluginActionIcon>,
}

/// The glyphs a plugin's button may be drawn with. The window draws each one;
/// the plugin only names it.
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

/// The kinds of field a plugin may declare. The page draws each one; the
/// plugin draws nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "kebab-case")]
pub enum PluginSettingKind {
    Text,
    /// A password, token or key. Kept in the keyring and never sent back to
    /// the window once entered.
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
    /// A line under the field. Empty for none.
    pub help: String,
    pub kind: PluginSettingKind,
    /// A `select` field's choices; empty for every other kind.
    pub options: Vec<PluginSettingOption>,
    /// A `number` field's range.
    pub min: Option<f64>,
    pub max: Option<f64>,
    /// What the plugin reads when nothing is entered, as text: `true` or
    /// `false` for a toggle. Never set for a secret.
    pub default: Option<String>,
    /// What the user entered, as text. Always `None` for a secret: the value
    /// stays in the keyring, and `is_set` is all the window is told.
    pub value: Option<String>,
    /// Whether the field holds something the user entered. For a secret, the
    /// only thing the window learns about it.
    pub is_set: bool,
    /// A `text` field holding an address the plugin may send requests to.
    /// The page says so beside it, because entering one is a grant.
    pub reaches: bool,
}

/// One theme directory, read but not understood: the backend does not parse
/// any of its files. Validation is the frontend's, because it is the frontend
/// that knows which custom properties the UI reads and what ui.css may contain.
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
    /// Contents of `ui.css`, when present. Optional rules, animations and
    /// layout tweaks scoped with `[data-theme]` and `[data-ui]`.
    #[serde(default)]
    pub ui_stylesheet: String,
}

/// What one conversation is worth, and what the whole archive weighs.
///
/// The counts are what makes a retention setting believable: a window nobody
/// can see the effect of is a window nobody will trust.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveSummary {
    /// Every message this client has kept, across every network.
    pub messages: u64,
    /// What the database costs on disk, indexes and search included.
    pub bytes: u64,
    /// How long this network keeps messages, in days. `None` is forever.
    pub network_days: Option<u32>,
    /// The same for the conversation asked about, when one was. `None` is
    /// "whatever the network says" rather than "forever" — the override is
    /// absent, not set to keep.
    pub target_days: Option<u32>,
    /// Whether that override exists at all, which `target_days` cannot say.
    pub target_override: bool,
    /// How many messages the window took when the app last started. Said here
    /// because pruning happens before any network exists and so has no console
    /// to say it in, and this is the screen somebody who set a window comes
    /// back to.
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
    /// Every message this client has kept. Networks and credentials stay:
    /// clearing what was said is not asking to be logged out.
    Everything,
}

/// Which optional parts this build of ircx was compiled with. The window leaves
/// out what a build lacks rather than offering it and failing when it is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct BuildFeatures {
    /// DCC file transfers.
    pub dcc: bool,
}
