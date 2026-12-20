//! The plugins ircx carries inside itself: Uploads, built from
//! `plugins/uploads` by `build.rs`.
//!
//! Offered to the library at every start. It is installed the first time, and
//! updated with ircx while it is still the one ircx installed; one the user
//! removed is never put back. See `Library::offer_bundled`.

use ircx_core::uploads::{move_upload_provider, Moved};
use ircx_core::{Offered, PluginRuntime};
use ircx_store::Store;
use tracing::{info, warn};

pub const UPLOADS_ID: &str = "uploads";
const UPLOADS_MANIFEST: &[u8] = include_bytes!("../../plugins/uploads/plugin.json");
const UPLOADS_CODE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/uploads.wasm"));

/// Offers Uploads, then moves an earlier ircx's upload provider into it.
pub fn offer(runtime: &PluginRuntime, store: &Store) {
    match runtime.offer_bundled(UPLOADS_MANIFEST, UPLOADS_CODE) {
        Ok(Offered::Installed(_)) => info!("installed Uploads"),
        Ok(Offered::Updated(installed)) => {
            info!(version = %installed.manifest.version, "updated Uploads");
        }
        Ok(Offered::Current | Offered::Declined | Offered::Theirs) => {}
        Err(error) => warn!(%error, "could not install Uploads"),
    }
    match move_upload_provider(store, runtime, UPLOADS_ID) {
        Ok(Moved::Nothing) => {}
        Ok(Moved::Whole) => info!("moved the upload provider into Uploads"),
        Ok(Moved::Partly(refused)) => warn!(
            ?refused,
            "moved the upload provider into Uploads, but not all of it, so it is granted nothing"
        ),
        Err(error) => {
            warn!(%error, "could not move the upload provider into Uploads; trying again next start")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `build.rs` embedded is a plugin ircx would install from a
    /// folder: a manifest it accepts, and a WebAssembly component.
    #[test]
    fn the_embedded_plugin_is_one_ircx_accepts() {
        let manifest =
            ircx_core::Manifest::parse(UPLOADS_MANIFEST).expect("a manifest ircx accepts");
        assert_eq!(manifest.id, UPLOADS_ID);
        assert!(UPLOADS_CODE.starts_with(b"\0asm"), "a WebAssembly binary");
    }
}
