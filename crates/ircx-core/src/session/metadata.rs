//! `draft/metadata-2`: the keys this client follows on nicks and channels, and
//! the ones it sets on its own nick.

use std::time::Duration;

use super::*;

pub(crate) const CAP: &str = "draft/metadata-2";

#[cfg(feature = "calls")]
const FOLLOWED: &[&str] = &[crate::call::ROOM_KEY, crate::call::VOICE_KEY];
#[cfg(not(feature = "calls"))]
const FOLLOWED: &[&str] = &[];

/// Keys on this client's own nick that only mean something while this
/// connection says so, and are cleared when a connection finds them set.
#[cfg(feature = "calls")]
const OWN_PER_CONNECTION: &[&str] = &[crate::call::ROOM_KEY];
#[cfg(not(feature = "calls"))]
const OWN_PER_CONNECTION: &[&str] = &[];

const SYNC_LATER_DEFAULT: Duration = Duration::from_secs(5);

impl SessionState {
    pub(crate) fn metadata_enabled(&self) -> bool {
        self.caps.is_enabled(CAP)
    }

    pub fn metadata(&self, target: &str, key: &str) -> Option<&str> {
        self.metadata
            .get(&self.fold(target))
            .and_then(|values| values.get(key))
            .map(String::as_str)
    }

    /// Subscribes once the capability is on, before `CAP END` where the
    /// server allows it, so the first joins already carry the keys.
    pub(super) fn subscribe_metadata(&mut self) {
        if !self.metadata_enabled() || FOLLOWED.is_empty() || self.metadata_subscribed {
            return;
        }
        self.metadata_subscribed = true;
        let mut params = vec!["*", "SUB"];
        params.extend_from_slice(FOLLOWED);
        self.send_command("METADATA", &params);
    }

    pub(crate) fn set_own_metadata(&mut self, key: &str, value: Option<&str>) {
        if !self.metadata_enabled() {
            return;
        }
        match value {
            Some(value) => {
                self.own_metadata.insert(key.to_string());
                self.send_command("METADATA", &["*", "SET", key, value]);
            }
            None => {
                self.own_metadata.remove(key);
                self.send_command("METADATA", &["*", "SET", key]);
            }
        }
    }

    /// The spec's notification, `METADATA <target> <key> <visibility> [value]`.
    pub(super) fn handle_metadata(&mut self, message: &Message) {
        let (Some(target), Some(key)) = (message.param(0), message.param(1)) else {
            return;
        };
        let value = message.param(3).map(str::to_string);
        self.store_metadata(target, key, value);
    }

    /// `true` when the numeric was metadata's, handled or deliberately not.
    pub(super) fn on_metadata_numeric(&mut self, code: u16, params: &[String]) -> bool {
        match code {
            RPL_KEYVALUE => {
                if let [target, key, _visibility, value, ..] = params {
                    self.store_metadata(target, key, Some(value.clone()));
                }
            }
            RPL_KEYNOTSET => {
                if let [target, key, ..] = params {
                    self.store_metadata(target, key, None);
                }
            }
            RPL_METADATASYNCLATER => {
                if let Some(target) = params.first() {
                    let after = params
                        .get(1)
                        .and_then(|seconds| seconds.parse().ok())
                        .map_or(SYNC_LATER_DEFAULT, Duration::from_secs);
                    self.metadata_syncs
                        .push((target.clone(), Instant::now() + after));
                }
            }
            RPL_WHOISKEYVALUE | RPL_METADATASUBOK | RPL_METADATAUNSUBOK | RPL_METADATASUBS => {}
            _ => return false,
        }
        true
    }

    pub(crate) fn sync_metadata_due(&mut self, now: Instant) {
        let (due, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.metadata_syncs)
            .into_iter()
            .partition(|(_, at)| *at <= now);
        self.metadata_syncs = waiting;
        for (target, _) in due {
            self.send_command("METADATA", &[&target, "SYNC"]);
        }
    }

    fn store_metadata(&mut self, target: &str, key: &str, value: Option<String>) {
        if !FOLLOWED.contains(&key) && !self.is_me(target) {
            return;
        }
        let folded = self.fold(target);
        match &value {
            Some(value) => {
                self.metadata
                    .entry(folded)
                    .or_default()
                    .insert(key.to_string(), value.clone());
            }
            None => {
                if let Some(values) = self.metadata.get_mut(&folded) {
                    values.remove(key);
                    if values.is_empty() {
                        self.metadata.remove(&folded);
                    }
                }
            }
        }
        if value.is_some()
            && self.is_me(target)
            && OWN_PER_CONNECTION.contains(&key)
            && !self.keeps_own_metadata(key)
        {
            self.set_own_metadata(key, None);
        }
    }

    fn keeps_own_metadata(&self, key: &str) -> bool {
        self.own_metadata.contains(key)
    }

    pub(crate) fn metadata_renamed(&mut self, old: &str, new: &str) {
        let (old, new) = (self.fold(old), self.fold(new));
        if let Some(values) = self.metadata.remove(&old) {
            self.metadata.insert(new, values);
        }
    }

    /// Forgets a nick's keys once no channel is shared with it, since the
    /// server stops telling this client about changes then.
    pub(crate) fn metadata_unless_shared(&mut self, nick: &str) {
        let folded = self.fold(nick);
        let shared = self
            .channels
            .values()
            .any(|channel| channel.joined && channel.members.contains_key(&folded));
        if !shared && !self.is_me(nick) {
            self.metadata.remove(&folded);
        }
    }

    /// Forgets a channel this client left, and every nick only it shared.
    pub(crate) fn metadata_left(&mut self, channel: &str) {
        let folded = self.fold(channel);
        self.metadata.remove(&folded);
        let nicks: Vec<String> = self.metadata.keys().cloned().collect();
        for nick in nicks {
            if !self.channels.contains_key(&nick) {
                self.metadata_unless_shared(&nick);
            }
        }
    }

    pub(crate) fn reset_metadata(&mut self) {
        self.metadata.clear();
        self.metadata_syncs.clear();
        self.metadata_subscribed = false;
        self.own_metadata.clear();
    }
}

#[cfg(all(test, feature = "calls"))]
mod tests {
    use crate::call::{ROOM_KEY, VOICE_KEY};
    use crate::calls::tests::session;
    use crate::Action;

    use super::*;

    fn sent(actions: &[Action]) -> Vec<String> {
        actions
            .iter()
            .filter_map(|action| match action {
                Action::Send { line, .. } => Some(line.clone()),
                _ => None,
            })
            .collect()
    }

    fn with_metadata() -> SessionState {
        let mut session = session();
        session.caps.record_available(CAP);
        session.caps.ack(CAP);
        session
    }

    #[test]
    fn subscribes_when_the_capability_is_acknowledged() {
        let mut session = session();
        session.registered = false;
        session.on_line(
            ":ergo.test CAP * LS :message-tags draft/metadata-2=before-connect,max-subs=100",
        );
        let actions = session.on_line(":ergo.test CAP * ACK :draft/metadata-2");
        let lines = sent(&actions);
        let sub = lines
            .iter()
            .position(|line| line.starts_with("METADATA * SUB"));
        let end = lines.iter().position(|line| line == "CAP END");
        assert_eq!(
            lines[sub.unwrap()],
            format!("METADATA * SUB {ROOM_KEY} {VOICE_KEY}")
        );
        assert!(sub < end, "{lines:?}");
    }

    #[test]
    fn a_server_without_metadata_is_sent_none() {
        let mut session = session();
        session.subscribe_metadata();
        session.set_own_metadata(ROOM_KEY, Some("#dev"));
        assert!(sent(&session.drain()).is_empty());
    }

    #[test]
    fn the_join_batch_fills_nicks_and_the_channel_before_names() {
        let mut session = with_metadata();
        session.on_line(":me!u@h JOIN #dev");
        session.on_line(":ergo.test BATCH +3 metadata #dev");
        session.on_line(&format!("@batch=3 :ergo.test 761 * #dev {VOICE_KEY} * 1"));
        session.on_line(&format!("@batch=3 :ergo.test 761 * Ann {ROOM_KEY} * #dev"));
        session.on_line(":ergo.test BATCH -3");
        session.on_line(":ergo.test 353 me = #dev :@Ann me");
        assert_eq!(session.metadata("#DEV", VOICE_KEY), Some("1"));
        assert_eq!(session.metadata("ann", ROOM_KEY), Some("#dev"));
    }

    #[test]
    fn changes_arrive_as_numerics_or_as_metadata_lines() {
        let mut session = with_metadata();
        session.on_line(&format!(":ergo.test 761 * ann {ROOM_KEY} * #dev"));
        assert_eq!(session.metadata("ann", ROOM_KEY), Some("#dev"));
        session.on_line(&format!(":ergo.test 766 * ann {ROOM_KEY} :Key deleted"));
        assert_eq!(session.metadata("ann", ROOM_KEY), None);
        session.on_line(&format!(":ergo.test METADATA bob {ROOM_KEY} * :#ops"));
        assert_eq!(session.metadata("bob", ROOM_KEY), Some("#ops"));
        session.on_line(&format!(":ergo.test METADATA bob {ROOM_KEY} *"));
        assert_eq!(session.metadata("bob", ROOM_KEY), None);
    }

    #[test]
    fn metadata_replies_stay_out_of_the_server_tab() {
        let mut session = with_metadata();
        let actions = session.on_line(&format!(":ergo.test 766 me ann {ROOM_KEY} :Key deleted"));
        assert!(!actions.iter().any(|action| matches!(
            action,
            Action::Emit(event) if matches!(event.as_ref(), ircx_ipc::IrcxEvent::MessagesAppended { .. })
        )));
    }

    #[test]
    fn keys_nobody_follows_are_not_kept() {
        let mut session = with_metadata();
        session.on_line(":ergo.test 761 * ann avatar * https://example.org/a.png");
        assert_eq!(session.metadata("ann", "avatar"), None);
    }

    #[test]
    fn a_room_key_left_over_on_this_nick_is_cleared() {
        let mut session = with_metadata();
        let actions = session.on_line(&format!(":ergo.test 761 * me {ROOM_KEY} * #dev"));
        assert_eq!(sent(&actions), vec![format!("METADATA * SET {ROOM_KEY}")]);
    }

    #[test]
    fn sets_and_clears_its_own_key() {
        let mut session = with_metadata();
        session.set_own_metadata(ROOM_KEY, Some("#dev"));
        session.set_own_metadata(ROOM_KEY, None);
        assert_eq!(
            sent(&session.drain()),
            vec![
                format!("METADATA * SET {ROOM_KEY} #dev"),
                format!("METADATA * SET {ROOM_KEY}"),
            ]
        );
    }

    #[test]
    fn follows_a_rename_and_forgets_who_left() {
        let mut session = with_metadata();
        session.on_line(":me!u@h JOIN #dev");
        session.on_line(":ergo.test 353 me = #dev :me ann bob");
        session.on_line(&format!(":ergo.test 761 * ann {ROOM_KEY} * #dev"));
        session.on_line(&format!(":ergo.test 761 * bob {ROOM_KEY} * #dev"));
        session.on_line(":ann!u@h NICK anne");
        assert_eq!(session.metadata("anne", ROOM_KEY), Some("#dev"));
        session.on_line(":anne!u@h PART #dev");
        assert_eq!(session.metadata("anne", ROOM_KEY), None);
        session.on_line(":bob!u@h QUIT :bye");
        assert_eq!(session.metadata("bob", ROOM_KEY), None);
    }

    #[test]
    fn leaving_a_channel_forgets_its_key_and_its_people() {
        let mut session = with_metadata();
        session.on_line(":me!u@h JOIN #dev");
        session.on_line(":ergo.test 353 me = #dev :me ann");
        session.on_line(&format!(":ergo.test 761 * #dev {VOICE_KEY} * 1"));
        session.on_line(&format!(":ergo.test 761 * ann {ROOM_KEY} * #dev"));
        session.on_line(":me!u@h PART #dev");
        assert_eq!(session.metadata("#dev", VOICE_KEY), None);
        assert_eq!(session.metadata("ann", ROOM_KEY), None);
    }

    #[test]
    fn a_sync_put_off_is_asked_for_when_due() {
        let mut session = with_metadata();
        session.on_line(":ergo.test 774 me #big 2");
        session.sync_metadata_due(Instant::now());
        assert!(sent(&session.drain()).is_empty());
        session.sync_metadata_due(Instant::now() + Duration::from_secs(3));
        assert_eq!(
            sent(&session.drain()),
            vec!["METADATA #big SYNC".to_string()]
        );
    }

    #[test]
    fn a_new_connection_starts_empty_and_subscribes_again() {
        let mut session = with_metadata();
        session.subscribe_metadata();
        session.on_line(&format!(":ergo.test 761 * ann {ROOM_KEY} * #dev"));
        session.on_disconnected("gone");
        assert_eq!(session.metadata("ann", ROOM_KEY), None);
        assert!(!session.metadata_subscribed);
    }
}
