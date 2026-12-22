//! The status icon, and the one thing it has to say.

use std::collections::HashMap;

use ircx_ipc::{IrcxEvent, NetworkId, TargetName};
use tauri::image::Image;
use tauri::menu::{Menu, MenuEvent, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};
use tracing::{debug, warn};

/// The id the tray is built under, so `AppHandle::tray_by_id` can find it again
/// from the event pump.
const TRAY_ID: &str = "ircx";

const SHOW: &str = "show";
const QUIT: &str = "quit";

/// The two states, as two files of one size.
const PLAIN: &[u8] = include_bytes!("../icons/tray-plain.png");
const MARKED: &[u8] = include_bytes!("../icons/tray-marked.png");

/// What is waiting, per conversation.
#[derive(Default)]
pub struct Attention {
    outstanding: HashMap<(NetworkId, TargetName), u32>,
}

impl Attention {
    /// Folds one event in.
    pub fn apply(&mut self, event: &IrcxEvent) -> bool {
        let before = self.wanted();
        match event {
            IrcxEvent::ChannelUpdated { channel } => {
                self.set(&channel.network, &channel.name, channel.highlights);
            }
            IrcxEvent::QueryUpdated { query } => {
                self.set(&query.network, &query.nick, query.unread);
            }
            IrcxEvent::ChannelRemoved { network, name } => {
                self.outstanding.remove(&(network.clone(), name.clone()));
            }
            IrcxEvent::QueryRemoved { network, nick } => {
                self.outstanding.remove(&(network.clone(), nick.clone()));
            }
            // The `QueryUpdated` that follows names the new nick and puts back
            // whatever is still outstanding, so only the old name goes here.
            IrcxEvent::QueryRenamed { network, from, .. } => {
                self.outstanding.remove(&(network.clone(), from.clone()));
            }
            // No `ChannelRemoved` arrives for the conversations on a network
            // being forgotten, so they would sit here marking the icon for a
            // network that no longer exists.
            IrcxEvent::NetworkRemoved { network } => {
                self.outstanding.retain(|(on, _), _| on != network);
            }
            _ => {}
        }
        self.wanted() != before
    }

    fn set(&mut self, network: &NetworkId, target: &TargetName, count: u32) {
        let key = (network.clone(), target.clone());
        match count {
            0 => self.outstanding.remove(&key),
            _ => self.outstanding.insert(key, count),
        };
    }

    /// Whether anything is waiting to be read.
    pub fn wanted(&self) -> bool {
        !self.outstanding.is_empty()
    }
}

/// Builds the status icon, or returns `None` when the desktop has nowhere to
/// put one.
pub fn build(app: &AppHandle) -> Option<TrayIcon> {
    let show = MenuItem::with_id(app, SHOW, "Show ircx", true, None::<&str>).ok()?;
    let quit = MenuItem::with_id(app, QUIT, "Quit ircx", true, None::<&str>).ok()?;
    let menu = Menu::with_items(app, &[&show, &quit]).ok()?;

    let built = TrayIconBuilder::with_id(TRAY_ID)
        .icon(Image::from_bytes(PLAIN).ok()?)
        .tooltip("ircx")
        .menu(&menu)
        // Windows and macOS only, both of them.
        .show_menu_on_left_click(false)
        .on_menu_event(on_menu)
        .on_tray_icon_event(on_click)
        .build(app);

    match built {
        Ok(tray) => Some(tray),
        Err(error) => {
            warn!(%error, "no status icon: the desktop has nowhere to put one");
            None
        }
    }
}

/// Whether an icon was built.
pub fn available(app: &AppHandle) -> bool {
    app.tray_by_id(TRAY_ID).is_some()
}

/// Swaps the icon for the state the reader is in.
pub fn mark(app: &AppHandle, wanted: bool) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    let Ok(icon) = Image::from_bytes(if wanted { MARKED } else { PLAIN }) else {
        return;
    };
    if let Err(error) = tray.set_icon(Some(icon)) {
        debug!(%error, "the status icon would not take a new image");
    }
}

/// Brings the window back from wherever it went — hidden to the tray,
/// minimised, or behind everything else.
pub fn show(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
}

fn on_menu(app: &AppHandle, event: MenuEvent) {
    match event.id.as_ref() {
        SHOW => show(app),
        // The only way out once the close button stops being one.
        QUIT => app.exit(0),
        _ => {}
    }
}

fn on_click(tray: &TrayIcon, event: TrayIconEvent) {
    if let TrayIconEvent::Click {
        button: MouseButton::Left,
        button_state: MouseButtonState::Up,
        ..
    } = event
    {
        show(tray.app_handle());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ircx_ipc::{Channel, Query};

    fn channel(name: &str, highlights: u32) -> IrcxEvent {
        IrcxEvent::ChannelUpdated {
            channel: Channel {
                network: "net".into(),
                name: name.into(),
                topic: None,
                modes: String::new(),
                joined: true,
                member_count: 1,
                unread: highlights + 3,
                highlights,
                muted: false,
            },
        }
    }

    fn query(nick: &str, unread: u32) -> IrcxEvent {
        IrcxEvent::QueryUpdated {
            query: Query {
                network: "net".into(),
                nick: nick.into(),
                account: None,
                unread,
                online: true,
                muted: false,
            },
        }
    }

    fn wanted_after(events: &[IrcxEvent]) -> bool {
        let mut attention = Attention::default();
        for event in events {
            attention.apply(event);
        }
        attention.wanted()
    }

    /// The distinction the sidebar draws: a channel raises you by name, so its
    /// unread count is not what the tray is about.
    #[test]
    fn a_busy_channel_that_never_named_you_leaves_the_icon_alone() {
        assert!(!wanted_after(&[channel("#ircx", 0)]));
    }

    #[test]
    fn a_highlight_marks_it_and_reading_the_channel_takes_the_mark_off() {
        let mut attention = Attention::default();

        assert!(attention.apply(&channel("#ircx", 1)));
        assert!(attention.wanted());
        assert!(attention.apply(&channel("#ircx", 0)));
        assert!(!attention.wanted());
    }

    /// A query is addressed to you by existing, so its plain unread counts.
    #[test]
    fn a_private_message_marks_it() {
        assert!(wanted_after(&[query("sable", 1)]));
    }

    /// The icon has one state, so only the first and last of a run are worth
    /// an image swap.
    #[test]
    fn only_crossing_zero_is_reported_as_a_change() {
        let mut attention = Attention::default();

        assert!(attention.apply(&channel("#ircx", 1)));
        assert!(!attention.apply(&channel("#ircx", 2)));
        assert!(!attention.apply(&channel("#rust", 5)));
        assert!(!attention.apply(&channel("#ircx", 0)));
        assert!(attention.apply(&channel("#rust", 0)));
    }

    #[test]
    fn one_conversation_going_quiet_leaves_the_others_marked() {
        assert!(wanted_after(&[
            channel("#ircx", 1),
            query("sable", 2),
            channel("#ircx", 0),
        ]));
    }

    #[test]
    fn a_closed_conversation_takes_its_mark_with_it() {
        assert!(!wanted_after(&[
            channel("#ircx", 4),
            IrcxEvent::ChannelRemoved {
                network: "net".into(),
                name: "#ircx".into(),
            },
        ]));
        assert!(!wanted_after(&[
            query("sable", 4),
            IrcxEvent::QueryRemoved {
                network: "net".into(),
                nick: "sable".into(),
            },
        ]));
    }

    /// Nothing announces the conversations on a removed network one by one, so
    /// a mark left behind would outlive the network that earned it.
    #[test]
    fn a_removed_network_takes_every_mark_on_it() {
        let mut attention = Attention::default();
        attention.apply(&channel("#ircx", 2));
        attention.apply(&query("sable", 1));

        assert!(attention.apply(&IrcxEvent::NetworkRemoved {
            network: "net".into(),
        }));
        assert!(!attention.wanted());
    }

    /// A rename is a move: the old name has to go, and the update that follows
    /// it puts whatever is still unread under the new one.
    #[test]
    fn a_renamed_query_keeps_its_mark_under_the_new_name() {
        let mut attention = Attention::default();
        attention.apply(&query("sable", 2));

        attention.apply(&IrcxEvent::QueryRenamed {
            network: "net".into(),
            from: "sable".into(),
            to: "basil".into(),
        });
        assert!(!attention.wanted());

        attention.apply(&query("basil", 2));
        assert!(attention.wanted());
    }
}
