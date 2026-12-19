//! Settings that are written down and passed on to every network: the tray, idle, highlights, hushed nicks, mutes, ignores and MONITOR.

use super::*;

impl App {
    /// What the close button does, as the window's own handler asks it.
    pub fn close_to_tray(&self) -> bool {
        self.close_to_tray.load(Ordering::Relaxed)
    }

    /// Writes the choice down and moves the copy the close handler reads.
    pub fn set_close_to_tray(&self, hide: bool) -> Result<(), String> {
        self.store.set_close_to_tray(hide).map_err(describe)?;
        self.close_to_tray.store(hide, Ordering::Relaxed);
        Ok(())
    }

    /// Writes the words that raise a conversation, then hands them to every
    /// network that has a session.
    ///
    /// A word is trimmed and an empty one dropped here rather than in the
    /// store: the list arrives from a text field, where a blank line is a
    /// keystroke rather than an intention, and a word of no characters would
    /// match nothing anyway.
    ///
    /// The store is written first. A network too busy to be told picks the list
    /// up the next time it starts, and losing the write to save a send nobody
    /// is waiting for would be the wrong way round.
    /// Hands every network the window's answer to whether the reader is still
    /// at it. What to do about it is each session's, which is where a `/away`
    /// the reader typed is known about.
    pub async fn set_idle(&self, idle: bool) -> Result<(), String> {
        // Collected before the awaits, because `guard` is a std lock — the
        // same shape as `set_highlight_words` below, and for the same reason.
        let senders: Vec<_> = self.guard().values().map(NetworkHandle::commands).collect();
        for sender in senders {
            let changed = SessionCommand::IdleChanged { idle };
            match timeout(REPLY_TIMEOUT, sender.send(changed)).await {
                Ok(Ok(())) => {}
                Ok(Err(_)) => warn!("a network stopped before it could be told the reader moved"),
                Err(_) => warn!("a network was too busy to be told the reader moved"),
            }
        }
        Ok(())
    }

    pub async fn set_highlight_words(&self, words: Vec<String>) -> Result<(), String> {
        let words: Vec<String> = words
            .into_iter()
            .map(|word| word.trim().to_owned())
            .filter(|word| !word.is_empty())
            .collect();
        self.store.set_highlight_words(&words).map_err(describe)?;

        // Collected before the awaits, because `guard` is a std lock. The same
        // shape as `plugin_changed` below, and for the same reason.
        let senders: Vec<_> = self.guard().values().map(NetworkHandle::commands).collect();
        for sender in senders {
            let changed = SessionCommand::HighlightWordsChanged {
                words: words.clone(),
            };
            match timeout(REPLY_TIMEOUT, sender.send(changed)).await {
                Ok(Ok(())) => {}
                Ok(Err(_)) => warn!("a network stopped before it could be told the words changed"),
                Err(_) => warn!("a network was too busy to be told the words changed"),
            }
        }
        Ok(())
    }

    /// Writes whose lines never raise the reader and hands every session the
    /// new list.
    ///
    /// All of them rather than one, like the words and unlike a mute: a name
    /// here is not about a network, so every session holds the same list.
    pub async fn set_hushed_nicks(&self, nicks: Vec<String>) -> Result<(), String> {
        let nicks: Vec<String> = nicks
            .into_iter()
            .map(|nick| nick.trim().to_owned())
            .filter(|nick| !nick.is_empty())
            .collect();
        self.store.set_hushed_nicks(&nicks).map_err(describe)?;

        // Collected before the awaits, because `guard` is a std lock.
        let senders: Vec<_> = self.guard().values().map(NetworkHandle::commands).collect();
        for sender in senders {
            let changed = SessionCommand::HushedNicksChanged {
                nicks: nicks.clone(),
            };
            match timeout(REPLY_TIMEOUT, sender.send(changed)).await {
                Ok(Ok(())) => {}
                Ok(Err(_)) => warn!("a network stopped before it could be told who is hushed"),
                Err(_) => warn!("a network was too busy to be told who is hushed"),
            }
        }
        Ok(())
    }

    /// Writes a mute and hands the network its new list.
    ///
    /// One network rather than all of them, unlike the words: a mute names a
    /// conversation on a network, and the others hold nothing that changed.
    pub async fn set_muted(
        &self,
        network: &NetworkId,
        target: Option<&TargetName>,
        muted: bool,
    ) -> Result<(), String> {
        self.store
            .set_muted(network, target.map(String::as_str), muted)
            .map_err(describe)?;
        let held = self.store.muted_targets(network).map_err(describe)?;
        // Not `tell`, which reports a network that is not connected as an
        // error: muting a conversation on a network you are not on is a setting
        // somebody is allowed to change, and the session reads the list when it
        // next starts.
        self.tell_if_connected(network, SessionCommand::MutedChanged { muted: held })
            .await;
        Ok(())
    }

    /// Writes an ignore and hands the network its new set.
    ///
    /// One network, for the reason `set_muted` gives: a nick names a person on
    /// a network, and the same eight letters somewhere else are somebody else.
    pub async fn set_ignored(
        &self,
        network: &NetworkId,
        nick: &str,
        ignored: bool,
    ) -> Result<(), String> {
        self.store
            .set_ignored(network, nick, ignored)
            .map_err(describe)?;
        let held = self.store.ignored_nicks(network).map_err(describe)?;
        self.tell_if_connected(network, SessionCommand::IgnoredChanged { ignored: held })
            .await;
        Ok(())
    }

    pub async fn set_watched(
        &self,
        network: &NetworkId,
        nick: &str,
        watched: bool,
    ) -> Result<(), String> {
        self.store
            .set_watched_nick(network, nick, watched)
            .map_err(describe)?;
        let held = self.store.watched_nicks(network).map_err(describe)?;
        self.tell_if_connected(network, SessionCommand::WatchedChanged { watched: held })
            .await;
        Ok(())
    }
}
