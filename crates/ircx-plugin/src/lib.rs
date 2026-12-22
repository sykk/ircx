//! Sandboxed plugins.

use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Serialize};

mod data;
pub mod library;
pub mod manifest;
pub mod net;
pub mod runtime;
pub mod sandbox;
pub mod settings;

pub use library::{Installed, Library, LibraryError, Offered};
pub use manifest::{
    ActionIcon, ActionSpec, CommandSpec, Grants, Manifest, ManifestError, Permission,
};
pub use net::{FetchRequest, Fetched, Fetcher};
pub use runtime::{Annotator, Notifier, PluginAction, PluginRuntime, Route};
pub use sandbox::{Compiled, Sandbox};
pub use settings::{
    memory_secrets, no_secrets, SecretStore, Secrets, SelectOption, SettingError, SettingKind,
    SettingSpec, Settings,
};

/// What the host allows a plugin to cost.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Wall clock for one call, including anything a host function waits for.
    pub call: Duration,
    /// Bytes of linear memory a plugin may grow to.
    pub memory: usize,
    /// How much longer than `call` the host waits before deciding a plugin is
    /// not coming back at all.
    pub grace: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            // Room for a network request, because one host function makes one.
            call: Duration::from_millis(2_000),
            memory: 8 << 20,
            grace: Duration::from_millis(250),
        }
    }
}

/// A slash command the user typed, on its way to the plugin that owns it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommandRequest {
    pub command: String,
    pub args: String,
    /// The conversation it was typed in.
    pub target: String,
    /// The user's own nickname on that network.
    pub nick: String,
    /// Recent messages in `target`, oldest first.
    #[serde(default)]
    pub messages: Vec<ContextMessage>,
}

/// A line the user is about to send, on its way through the plugins granted
/// `transform-outgoing` for its conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingRequest {
    pub target: String,
    /// The user's own nick on that network.
    pub nick: String,
    /// As typed, or as the plugin before this one left it.
    pub text: String,
    /// Typed with `/me`.
    pub action: bool,
}

/// What a plugin made of a line the user is about to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutgoingAnswer {
    Keep,
    /// Send this instead, as the user's own line.
    Replace(String),
    /// Do not send it, for this reason.
    Stop(String),
}

/// A plugin that may change what the user sends in a conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transformer {
    pub plugin: String,
}

/// A batch of messages that arrived in one conversation, handed to every
/// annotator that reaches it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnnotateRequest {
    pub target: String,
    pub messages: Vec<ArrivedMessage>,
}

/// Carries the id the note will be filed under, which `ContextMessage` has no
/// reason to: a command's history is read, not answered.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArrivedMessage {
    /// The message's id, as the host knows it.
    pub id: String,
    pub nick: String,
    pub text: String,
    /// RFC 3339 UTC, as the archive holds it.
    pub time: String,
}

/// A batch of messages handed to every notification rule that reaches the
/// conversation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NotifyRequest {
    pub target: String,
    pub messages: Vec<ArrivedMessage>,
}

/// Which messages in the batch one rule thought worth interrupting the user
/// for, by [`ArrivedMessage::id`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NotifyReply {
    pub raised: Vec<String>,
}

/// What one annotator said about one batch.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AnnotateReply {
    pub notes: Vec<Note>,
}

/// Sanitised by the host, for the reason a command's `content` is: no
/// isolation mechanism makes returned text safe to display.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    /// The `ArrivedMessage::id` this is about.
    pub message: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextMessage {
    pub nick: String,
    pub text: String,
    /// RFC 3339 UTC, as the archive holds it.
    pub time: String,
}

/// A message the plugin asked the host to send, already checked against
/// `send-messages` and the plugin's channels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outgoing {
    pub target: String,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandReply {
    /// What to show in the conversation.
    pub content: Option<String>,
    pub sends: Vec<Outgoing>,
    /// Requests the plugin started, already checked against its grants, for the
    /// host to run after the call returns.
    pub requests: Vec<PluginRequest>,
}

/// An action the user pressed, on its way to the plugin that declared it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionRequest {
    pub action: String,
    pub target: String,
    pub nick: String,
    /// What the user picked or dropped, for an action that picks files.
    pub files: Vec<std::path::PathBuf>,
}

/// A request a plugin started, checked against its grants and with any file
/// handle turned back into the path the user picked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginRequest {
    /// Unique for the life of the process, so a finished request cannot be
    /// mistaken for another plugin's.
    pub id: u64,
    /// What the progress line says it is doing, sanitised.
    pub label: String,
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: PluginBody,
    /// The host is one the user typed into a setting that reaches, so it may be
    /// on their own network: self-hosted storage behind their router is theirs
    /// to send to.
    pub user_named_host: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginBody {
    Empty,
    Bytes(Vec<u8>),
    File(std::path::PathBuf),
    /// Sent one after another, from `start-request-parts`.
    Parts(Vec<PluginPart>),
}

/// One piece of a [`PluginBody::Parts`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginPart {
    Bytes(Vec<u8>),
    File(std::path::PathBuf),
}

/// What the server answered to a plugin's request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// Why a call produced no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The plugin threw.
    Raised(String),
    /// The deadline passed and the runtime was interrupted.
    Timeout,
    /// The plugin asked for more memory than it is allowed.
    OutOfMemory,
    /// The plugin asked for something it was not granted.
    Denied(Permission),
    /// One command tried to send more messages than a command may.
    Flooded,
    /// Nothing came back at all, so the plugin's thread is parked somewhere the
    /// deadline cannot reach.
    Unresponsive,
    /// The host could not load or run it: unreadable code, no runtime.
    Host(String),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Raised(message) => write!(f, "failed: {message}"),
            Self::Timeout => write!(f, "took too long and was stopped"),
            Self::OutOfMemory => write!(f, "used more memory than it is allowed and was stopped"),
            Self::Denied(permission) => write!(
                f,
                "tried to {}, which you have not allowed",
                denied(*permission)
            ),
            Self::Flooded => write!(f, "tried to send more messages than one command may"),
            Self::Unresponsive => write!(f, "stopped responding and was disconnected"),
            Self::Host(why) => write!(f, "could not be run: {why}"),
        }
    }
}

/// The permission read back as the thing the plugin was doing, so the sentence
/// in `Failure` reads as one.
fn denied(permission: Permission) -> &'static str {
    match permission {
        Permission::ReadMessages => "read this conversation",
        Permission::SendMessages => "send a message",
        Permission::AddCommands => "add a command",
        Permission::StoreLocalData => "store data on this computer",
        Permission::AccessChannels => "act in this conversation",
        Permission::NetworkRequests => "fetch something from the internet",
        Permission::RenderContent => "show text in this conversation",
        Permission::AnnotateMessages => {
            "read messages as they arrive and note something beside them"
        }
        Permission::RaiseNotifications => {
            "read messages as they arrive and decide which are worth interrupting you for"
        }
        Permission::UseSecrets => "read a password or key from its settings",
        Permission::AddActions => "add a button beside where you type",
        Permission::ReadPickedFiles => "read a file you picked for it",
        Permission::TransformOutgoing => "change what you send",
    }
}

/// A failure with the plugin it belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginFailure {
    pub plugin: String,
    pub failure: Failure,
}

impl fmt::Display for PluginFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "The plugin \"{}\" {}", self.plugin, self.failure)
    }
}

impl std::error::Error for PluginFailure {}
