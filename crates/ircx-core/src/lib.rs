//! Capability negotiation, SASL, session state, and command dispatch. Owns the
//! connection task per network and emits `ircx_ipc::IrcxEvent`.
//!
//! `SessionState` is where the protocol lives and it does no I/O: lines go in,
//! [`Action`]s come out. `spawn_network` is the only part that touches a
//! socket, which is what lets the state machine be driven by a script in a
//! test.
//!
//! Plugins hang off the same command path: a network spawned with a
//! [`PluginRuntime`] routes a slash command no built-in claims to the plugin
//! that owns it. Without one, nothing about plugins is built, started or paid
//! for.

mod archive;
mod caps;
mod casemap;
mod client;
#[cfg(feature = "dcc")]
pub mod dcc;
mod dispatch;
mod history;
mod isupport;
mod message;
mod multiline;
mod numeric;
pub mod plugins;
mod read_marker;
mod sasl;
mod scram;
mod session;
mod sts;
mod task;
mod text;
#[cfg(feature = "dcc")]
mod transfers;
pub mod uploads;
mod who;

pub use caps::SUPPORTED as SUPPORTED_CAPS;
pub use casemap::CaseMapping;
pub use client::version_reply;
pub use isupport::ISupport;
pub use plugins::{
    chosen_grants, describe_action, describe_permissions, describe_plugin, network_for_plugins,
    press_action, run_plugin, spoken, transform_line, PluginCall,
};
pub use session::{
    Action, PageBack, Restored, SaslCredentials, SessionConfig, SessionState, SERVER_TARGET,
};
pub use task::{
    spawn_network, spawn_network_with_plugins, ArchiveWrites, NetworkHandle, SessionCommand,
};
#[cfg(feature = "dcc")]
pub use transfers::{TransferEndpoint, TransferJob};

/// The plugin system, re-exported so the application installs and grants
/// through the same types the session enforces against.
pub use ircx_plugin::{
    ActionSpec, CommandSpec, Grants, Installed, LibraryError, Limits as PluginLimits, Manifest,
    Offered, OutgoingAnswer, OutgoingRequest, Permission, PluginFailure, PluginRuntime,
    SecretStore, Secrets, Transformer,
};
