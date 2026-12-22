//! Types crossing the Tauri boundary.

pub mod command;
pub mod event;
pub mod model;

pub use command::*;
pub use event::*;
pub use model::*;

/// Stable across reconnects.
pub type NetworkId = String;

/// Channel name or query nick, cased as the server reported it.
pub type TargetName = String;
