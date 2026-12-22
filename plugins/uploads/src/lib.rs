//! Uploads: the plugin ircx ships with for sending a file and posting its link.

pub mod provider;
pub mod sigv4;

#[cfg(target_arch = "wasm32")]
mod plugin;
