//! What the window is told: channel and query entries and the events that carry them.

use super::*;

impl SessionState {
    pub(crate) fn touch_query(&mut self, nick: &str, account: Option<String>) {
        let key = self.fold(nick);
        let fresh = !self.queries.contains_key(&key);
        let query = self
            .queries
            .entry(key.clone())
            .or_insert_with(|| QueryState {
                nick: nick.to_string(),
                account: None,
                unread: 0,
                online: true,
            });
        if account.is_some() {
            query.account = account;
        }
        if fresh {
            self.actions
                .push(Action::Remember(OpenTarget::Query(nick.to_string())));
            self.emit_query(&key);
            if self.caps.is_enabled("draft/read-marker") {
                self.send_command("MARKREAD", &[nick]);
            }
            self.sync_monitor();
        }
    }

    pub(super) fn request_query_markers(&mut self) {
        if !self.caps.is_enabled("draft/read-marker") {
            return;
        }
        let queries: Vec<String> = self
            .queries
            .values()
            .map(|query| query.nick.clone())
            .collect();
        for query in queries {
            self.send_command("MARKREAD", &[&query]);
        }
    }

    pub(crate) fn channel_entry(&mut self, key: &str, name: &str) -> &mut ChannelState {
        self.channels
            .entry(key.to_string())
            .or_insert_with(|| ChannelState {
                name: name.to_string(),
                ..ChannelState::default()
            })
    }

    pub(super) fn channel_name(&self, key: &str) -> TargetName {
        self.channels
            .get(key)
            .map(|channel| channel.name.clone())
            .unwrap_or_else(|| key.to_string())
    }

    pub(crate) fn channel(&self, key: &str) -> Channel {
        let state = self.channels.get(key);
        Channel {
            network: self.config.network.clone(),
            name: state.map(|c| c.name.clone()).unwrap_or_default(),
            topic: state.and_then(|c| c.topic.clone()),
            modes: state.map(|c| c.modes.clone()).unwrap_or_default(),
            joined: state.is_some_and(|c| c.joined),
            member_count: state.map(|c| c.members.len() as u32).unwrap_or_default(),
            unread: state.map(|c| c.unread).unwrap_or_default(),
            highlights: state.map(|c| c.highlights).unwrap_or_default(),
            muted: self.is_muted(key),
        }
    }

    pub(crate) fn query(&self, key: &str) -> Query {
        let state = self.queries.get(key);
        Query {
            network: self.config.network.clone(),
            nick: state.map(|q| q.nick.clone()).unwrap_or_default(),
            account: state.and_then(|q| q.account.clone()),
            unread: state.map(|q| q.unread).unwrap_or_default(),
            online: state.is_some_and(|q| q.online),
            muted: self.is_muted(key),
        }
    }

    pub(super) fn member_list(&self, channel: &ChannelState) -> Vec<Member> {
        let mut members: Vec<&MemberState> = channel.members.values().collect();
        members.sort_by_key(|member| {
            let rank = member
                .prefixes
                .first()
                .and_then(|prefix| prefix.chars().next())
                .map(|prefix| self.isupport.rank(prefix))
                .unwrap_or(usize::MAX);
            (rank, self.fold(&member.nick))
        });
        members
            .into_iter()
            .map(|member| Member {
                nick: member.nick.clone(),
                account: member.account.clone(),
                prefixes: member.prefixes.clone(),
                away: member.away.clone(),
                realname: member.realname.clone(),
            })
            .collect()
    }

    pub(crate) fn emit_channel(&mut self, key: &str) {
        // A close drops the channel and parts it, so the server's PART echo
        // lands on one that is already gone. `channel` names a key it cannot
        // find with an empty string, which the sidebar drew as a nameless row.
        if !self.channels.contains_key(key) {
            return;
        }
        let channel = self.channel(key);
        self.emit(IrcxEvent::ChannelUpdated { channel });
    }

    pub(crate) fn emit_query(&mut self, key: &str) {
        let query = self.query(key);
        self.emit(IrcxEvent::QueryUpdated { query });
    }

    pub(super) fn emit_members(&mut self, key: &str) {
        let Some(channel) = self.channels.get(key) else {
            return;
        };
        let members = self.member_list(channel);
        let name = channel.name.clone();
        self.emit(IrcxEvent::MembersReplaced {
            network: self.config.network.clone(),
            channel: name,
            members,
        });
    }

    pub(super) fn emit_member(&mut self, key: &str, folded: &str) {
        let Some(channel) = self.channels.get(key) else {
            return;
        };
        let (Some(member), name) = (channel.members.get(folded), channel.name.clone()) else {
            return;
        };
        let member = Member {
            nick: member.nick.clone(),
            account: member.account.clone(),
            prefixes: member.prefixes.clone(),
            away: member.away.clone(),
            realname: member.realname.clone(),
        };
        self.emit(IrcxEvent::MemberUpdated {
            network: self.config.network.clone(),
            channel: name,
            member,
        });
    }

    pub(super) fn emit_caps(&mut self) {
        self.emit(IrcxEvent::CapsChanged {
            network: self.config.network.clone(),
            enabled: self.caps.enabled(),
        });
    }
}
