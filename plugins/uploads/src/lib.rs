//! Uploads: the plugin ircx ships with for sending a file and posting its
//! link.
//!
//! A button beside the composer, "Upload a file", asks ircx for files; a file
//! dropped on the window is offered to the same button. Each file goes to the
//! server in the settings, one at a time so the links arrive in the order the
//! files were picked, and the link is sent to the conversation as the user.
//! The file is streamed from disk by ircx: this plugin never holds it.
//!
//! `provider` and `sigv4` are plain Rust and tested natively. `plugin` is the
//! glue to ircx, and only exists in the WebAssembly build.

pub mod provider;
pub mod sigv4;

#[cfg(target_arch = "wasm32")]
mod plugin;
