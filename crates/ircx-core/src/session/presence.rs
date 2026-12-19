//! Away, idle, accounts, host changes, and MONITOR.

use super::*;

impl SessionState {
    /// The window reporting whether the reader is still at it.
    ///
    /// What counts as being at it is the window's question — it is where the
    /// keyboard is — and what to do about the answer is this one's.
    pub fn on_idle(&mut self, idle: bool) -> Vec<Action> {
        self.idle = idle;
        self.follow_idle();
        self.drain()
    }

    /// Says away, or comes back, where the idle timer is what decided it.
    ///
    /// An away the reader typed is left alone in both directions: going idle
    /// does not overwrite the reason they wrote, and touching the keyboard
    /// afterwards does not cancel it. `/back` while still idle is the same
    /// bargain read the other way — it is an explicit "I am here", so this
    /// leaves them here until they go idle again.
    pub(super) fn follow_idle(&mut self) {
        if !self.registered {
            return;
        }
        match (self.idle, self.away) {
            (true, None) => {
                let reason = self
                    .config
                    .away_message
                    .clone()
                    .unwrap_or_else(|| crate::dispatch::DEFAULT_AWAY.to_string());
                self.send_command("AWAY", &[&reason]);
                self.away = Some(AwaySource::Idle);
            }
            (false, Some(AwaySource::Idle)) => {
                self.send_command("AWAY", &[]);
                self.away = None;
            }
            _ => {}
        }
    }

    pub(crate) fn set_away_source(&mut self, source: Option<AwaySource>) {
        self.away = source;
    }

    pub(super) fn on_away_reply(&mut self, params: &[String]) {
        let (Some(nick), Some(reason)) = (params.first(), params.get(1)) else {
            return;
        };
        self.note(
            SERVER_TARGET,
            MessageKind::Server,
            format!("{nick} is away — {reason}"),
        );
    }

    pub(super) fn handle_away(&mut self, message: &Message) {
        let sender = self.sender_of(message);
        let reason = message.param(0).map(str::to_string);
        let folded = self.fold(&sender.nick);
        let keys: Vec<String> = self
            .channels
            .iter()
            .filter(|(_, channel)| channel.members.contains_key(&folded))
            .map(|(key, _)| key.clone())
            .collect();

        for key in keys {
            if let Some(member) = self
                .channels
                .get_mut(&key)
                .and_then(|channel| channel.members.get_mut(&folded))
            {
                member.away = reason.clone();
            }
            self.emit_member(&key, &folded);
        }
    }

    pub(super) fn handle_account(&mut self, message: &Message) {
        let sender = self.sender_of(message);
        let account = message
            .param(0)
            .filter(|account| *account != "*")
            .map(str::to_string);
        let folded = self.fold(&sender.nick);
        let keys: Vec<String> = self
            .channels
            .iter()
            .filter(|(_, channel)| channel.members.contains_key(&folded))
            .map(|(key, _)| key.clone())
            .collect();

        for key in keys {
            if let Some(member) = self
                .channels
                .get_mut(&key)
                .and_then(|channel| channel.members.get_mut(&folded))
            {
                member.account = account.clone();
            }
            self.emit_member(&key, &folded);
        }
        if let Some(query) = self.queries.get_mut(&folded) {
            query.account = account;
            self.emit_query(&folded);
        }
    }

    pub(super) fn handle_chghost(&mut self, message: &Message) {
        let sender = self.sender_of(message);
        if sender.is_self {
            self.user = message.param(0).map(str::to_string);
            self.host = message.param(1).map(str::to_string);
        }
    }

    /// Records that this nick was heard from, which is what takes back a quit.
    ///
    /// `online` latched: it was set once when the query was created and
    /// cleared on `QUIT`, so somebody who quit and came back stayed marked
    /// gone for the rest of the session. It is only ever false because a quit
    /// was seen and nothing has been heard since — a restored query has no
    /// evidence either way and is not called offline on a guess.
    pub(super) fn mark_online(&mut self, nick: &str) {
        let key = self.fold(nick);
        let Some(query) = self.queries.get_mut(&key) else {
            return;
        };
        if query.online {
            return;
        }
        query.online = true;
        self.emit_query(&key);
    }

    pub(super) fn on_monitor_status(&mut self, params: &[String], online: bool) {
        let Some(targets) = params.last() else {
            return;
        };
        for target in targets.split(',') {
            let nick = target.split_once('!').map_or(target, |(nick, _)| nick);
            let key = self.fold(nick);
            if let Some(query) = self.queries.get_mut(&key) {
                if query.online != online {
                    query.online = online;
                    self.emit_query(&key);
                }
            }
            if self.is_watched(nick) {
                let before = self.watch_status.insert(key, online);
                if before == Some(false) && online {
                    self.notice(
                        Severity::Info,
                        format!("{nick} is online"),
                        &format!("ircx-watch-online:{nick}"),
                    );
                }
            }
        }
    }

    pub(crate) fn sync_monitor(&mut self) {
        let Some(limit) = self.isupport.monitor else {
            self.monitored.clear();
            return;
        };
        if !self.registered {
            return;
        }

        let mut desired: Vec<(String, String)> = self
            .watched
            .iter()
            .map(|nick| (self.fold(nick), nick.clone()))
            .collect();
        desired.sort_by_key(|entry| entry.1.to_lowercase());
        desired.dedup_by(|a, b| a.0 == b.0);

        let mut queries: Vec<(String, String)> = self
            .queries
            .iter()
            .map(|(key, query)| (key.clone(), query.nick.clone()))
            .collect();
        queries.sort_by_key(|entry| entry.1.to_lowercase());
        for query in queries {
            if !desired.iter().any(|(key, _)| key == &query.0) {
                desired.push(query);
            }
        }
        if let Some(limit) = limit {
            desired.truncate(limit as usize);
        }

        let desired_keys: HashSet<String> = desired.iter().map(|(key, _)| key.clone()).collect();
        let removed: Vec<(String, String)> = self
            .monitored
            .iter()
            .filter(|(key, _)| !desired_keys.contains(*key))
            .map(|(key, nick)| (key.clone(), nick.clone()))
            .collect();
        for (key, nick) in removed {
            self.send_command("MONITOR", &["-", &nick]);
            self.monitored.remove(&key);
        }

        for (key, nick) in desired {
            if self.monitored.contains_key(&key) {
                continue;
            }
            if let Some(line) = build("MONITOR", &["+", &nick]) {
                self.send_line(line);
                self.monitored.insert(key, nick);
            }
        }
    }

    pub(crate) fn unmonitor(&mut self, key: &str, nick: &str) {
        if !self.is_watched(nick) && self.monitored.remove(key).is_some() {
            self.send_command("MONITOR", &["-", nick]);
        }
    }

    pub fn set_watched(&mut self, watched: Vec<String>) {
        self.watched = watched;
        let held: HashSet<String> = self.watched.iter().map(|nick| self.fold(nick)).collect();
        self.watch_status.retain(|key, _| held.contains(key));
        self.sync_monitor();
    }

    pub(crate) fn is_watched(&self, nick: &str) -> bool {
        let key = self.fold(nick);
        self.watched.iter().any(|held| self.fold(held) == key)
    }

    pub(crate) fn watch(&mut self, nick: &str, watched: bool) {
        if self.is_watched(nick) == watched {
            return;
        }
        let stored = if watched {
            self.watched.push(nick.to_string());
            nick.to_string()
        } else {
            let key = self.fold(nick);
            let stored = self
                .watched
                .iter()
                .find(|held| self.fold(held) == key)
                .cloned()
                .unwrap_or_else(|| nick.to_string());
            self.watched = self
                .watched
                .iter()
                .filter(|held| self.fold(held) != key)
                .cloned()
                .collect();
            self.watch_status.remove(&key);
            stored
        };
        self.sync_monitor();
        self.actions.push(Action::Watch {
            nick: stored,
            watched,
        });
    }
}
