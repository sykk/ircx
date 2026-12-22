//! Capability negotiation, SASL, session state, and command dispatch.

mod archive;
#[cfg(feature = "calls")]
pub mod call;
#[cfg(feature = "calls")]
mod calls;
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
mod read_marker;
mod sasl;
mod scram;
mod session;
mod sts;
mod task;
mod text;
#[cfg(feature = "dcc")]
mod transfers;
mod who;

pub use caps::SUPPORTED as SUPPORTED_CAPS;
pub use casemap::CaseMapping;
pub use client::version_reply;
pub use isupport::ISupport;
pub use session::{
    Action, PageBack, Restored, SaslCredentials, SessionConfig, SessionState, SERVER_TARGET,
};
pub use task::{spawn_network, ArchiveWrites, NetworkHandle, SessionCommand};
#[cfg(feature = "dcc")]
pub use transfers::{TransferEndpoint, TransferJob};
