//! A call's pictures on their way to whoever is watching: the window, through
//! a channel of its own rather than the session's events, which are no place
//! for eight megabytes a second.
//!
//! Each call has at most one watcher. Watching again replaces it, and a
//! picture nobody is ready for is dropped.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, PoisonError};

use ircx_media::video::Frame;
use tokio::sync::mpsc;

/// One picture of a call.
pub struct CallPicture {
    /// This side's camera, for the self-view; otherwise the other side.
    pub own: bool,
    pub frame: Frame,
}

/// How many pictures may wait for a slow watcher before more are dropped.
const WAITING: usize = 4;

fn watchers() -> std::sync::MutexGuard<'static, HashMap<String, mpsc::Sender<CallPicture>>> {
    static WATCHERS: OnceLock<Mutex<HashMap<String, mpsc::Sender<CallPicture>>>> = OnceLock::new();
    WATCHERS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// The pictures of call `id` from now on. Any earlier watcher's stream ends.
pub fn watch_call_video(id: &str) -> mpsc::Receiver<CallPicture> {
    let (sender, receiver) = mpsc::channel(WAITING);
    watchers().insert(id.to_string(), sender);
    receiver
}

/// Stops the pictures of call `id`; its watcher's stream ends.
pub fn stop_watching_call_video(id: &str) {
    watchers().remove(id);
}

/// Hands a picture to the call's watcher, if there is one with room.
pub(crate) fn show(id: &str, own: bool, frame: Frame) {
    let mut watchers = watchers();
    if let Some(watcher) = watchers.get(id) {
        if let Err(mpsc::error::TrySendError::Closed(_)) =
            watcher.try_send(CallPicture { own, frame })
        {
            watchers.remove(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_reaches_the_latest_watcher_only() {
        let frame = || ircx_media::video::test_pattern(4, 4, 0);
        let mut first = watch_call_video("tap-test");
        show("tap-test", false, frame());
        assert!(first.try_recv().is_ok());
        let mut second = watch_call_video("tap-test");
        show("tap-test", true, frame());
        assert!(first.try_recv().is_err(), "replaced");
        assert!(second.try_recv().unwrap().own);
        stop_watching_call_video("tap-test");
        assert!(second.try_recv().is_err());
        show("nobody-watches", false, frame());
    }
}
