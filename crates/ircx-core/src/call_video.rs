//! A call's pictures on their way to whoever is watching: the window, through
//! channels of its own rather than the session's events, which are no place
//! for eight megabytes a second.
//!
//! The same conversation can be open in two panes, so a call may have several
//! watchers, each let go of by its own number. A picture a watcher is not
//! ready for is dropped. Calls are told apart by network as well as id: the
//! caller chose the id, and may have used it on another network too.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, PoisonError};

use ircx_media::video::Frame;
use tokio::sync::mpsc;

/// One picture of a call.
#[derive(Clone)]
pub struct CallPicture {
    /// This side's camera, for the self-view; otherwise the other side.
    pub own: bool,
    /// In a voice room, whose picture it is, as their `RoomPerson::video`.
    pub from: Option<String>,
    pub frame: Frame,
}

/// How many pictures may wait for a slow watcher before more are dropped.
const WAITING: usize = 4;

struct Watcher {
    number: u32,
    pictures: mpsc::Sender<CallPicture>,
}

#[derive(Default)]
struct Watchers {
    last: u32,
    /// By network and call id.
    calls: HashMap<(String, String), Vec<Watcher>>,
}

fn watchers() -> std::sync::MutexGuard<'static, Watchers> {
    static WATCHERS: OnceLock<Mutex<Watchers>> = OnceLock::new();
    WATCHERS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// The pictures of a call from now on, and the number to stop them by.
pub fn watch_call_video(network: &str, id: &str) -> (u32, mpsc::Receiver<CallPicture>) {
    let (pictures, receiver) = mpsc::channel(WAITING);
    let mut watchers = watchers();
    watchers.last = watchers.last.wrapping_add(1);
    let number = watchers.last;
    watchers
        .calls
        .entry((network.to_string(), id.to_string()))
        .or_default()
        .push(Watcher { number, pictures });
    (number, receiver)
}

/// Stops one watcher's pictures; its stream ends and any other goes on.
pub fn stop_watching_call_video(number: u32) {
    watchers().calls.retain(|_, watching| {
        watching.retain(|watcher| watcher.number != number);
        !watching.is_empty()
    });
}

/// Hands a picture to each of the call's watchers that has room.
pub(crate) fn show(call: &(String, String), own: bool, from: Option<String>, frame: Frame) {
    let mut watchers = watchers();
    let Some(watching) = watchers.calls.get_mut(call) else {
        return;
    };
    let picture = CallPicture { own, from, frame };
    watching.retain(|watcher| {
        !matches!(
            watcher.pictures.try_send(picture.clone()),
            Err(mpsc::error::TrySendError::Closed(_))
        )
    });
    if watching.is_empty() {
        watchers.calls.remove(call);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_reaches_every_watcher_of_its_call() {
        let frame = || ircx_media::video::test_pattern(4, 4, 0);
        let call = |network: &str| (network.to_string(), "tap-test".to_string());
        let (one, mut first) = watch_call_video("ergo", "tap-test");
        let (_, mut second) = watch_call_video("ergo", "tap-test");
        let (_, mut elsewhere) = watch_call_video("libera", "tap-test");
        show(&call("ergo"), true, None, frame());
        assert!(first.try_recv().unwrap().own);
        assert!(second.try_recv().unwrap().own);
        assert!(elsewhere.try_recv().is_err(), "another network's call");

        // One pane closing leaves the other its pictures.
        stop_watching_call_video(one);
        show(&call("ergo"), false, None, frame());
        assert!(first.try_recv().is_err());
        assert!(!second.try_recv().unwrap().own);
        show(&call("nobody-watches"), false, None, frame());
    }
}
