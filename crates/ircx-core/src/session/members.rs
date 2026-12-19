//! Who is in a channel: NAMES and WHO, joins, parts, quits, kicks, nicks, topics.

use super::*;

impl SessionState {
    /// Like the other channel replies below it, this one only updates a channel
    /// the session already holds. `NAMES`, `TOPIC` and `MODE` can all be asked
    /// about a channel we are not in, and an answer to one of those is not a
    /// reason to put it in the user's channel list.
    pub(super) fn on_names(&mut self, params: &[String]) {
        let Some(name) = params.get(1) else { return };
        let entries = params.get(2).cloned().unwrap_or_default();
        let key = self.fold(name);
        let members: Vec<MemberState> = entries
            .split_whitespace()
            .map(|entry| {
                let (prefixes, rest) = self.isupport.split_prefixes(entry);
                // `userhost-in-names` appends the rest of the mask.
                let nick = rest.split('!').next().unwrap_or(rest);
                MemberState {
                    nick: nick.to_string(),
                    account: None,
                    prefixes,
                    away: None,
                    realname: None,
                }
            })
            .collect();

        if let Some(channel) = self.channels.get_mut(&key) {
            channel.names.extend(members);
        }
    }

    pub(super) fn on_end_of_names(&mut self, params: &[String]) {
        let Some(name) = params.first() else { return };
        let key = self.fold(name);
        let mapping = self.isupport.casemapping;
        let Some(channel) = self.channels.get_mut(&key) else {
            return;
        };
        channel.members = std::mem::take(&mut channel.names)
            .into_iter()
            .map(|member| (mapping.fold(&member.nick), member))
            .collect();
        // Read while the borrow is still here, written after it is gone.
        let asked = self.named.remove(&key).then(|| {
            let mut names: Vec<String> = channel
                .members
                .values()
                .map(|member| {
                    let prefix = member.prefixes.first().map(String::as_str).unwrap_or("");
                    format!("{prefix}{}", member.nick)
                })
                .collect();
            names.sort_by_key(|name| name.to_lowercase());
            names
        });
        self.emit_members(&key);
        self.emit_channel(&key);
        if let Some(names) = asked {
            let text = match names.is_empty() {
                true => format!("Nobody is in {name}"),
                false => format!("{} in {name}: {}", names.len(), names.join(", ")),
            };
            self.note(name, MessageKind::Client, text);
        }
    }

    /// One question per join, asked for everybody who was already there.
    ///
    /// `NAMES` arrives with the join and carries the prefixes and nothing else.
    /// Who is away comes from `away-notify`, which speaks only for somebody who
    /// moves while this client is watching, and an account and a real name come
    /// from an `extended-join`, which speaks only for somebody who arrives after
    /// it. Everybody already in the channel was drawn here, signed in to
    /// nothing and called nothing, and stayed that way until they went away
    /// again. A `WHO` is the one question that answers for all of them. #677.
    ///
    /// Sent unconditionally, on every join and so on every rejoin: what a
    /// reconnect into twenty channels costs is twenty lines through the same
    /// pacing every other line goes through, and a roster nobody asked about is
    /// a roster that is wrong for as long as nobody moves.
    pub(super) fn ask_who(&mut self, channel: &str) {
        let Some(line) = who::request(channel, self.isupport.whox) else {
            return;
        };
        self.pending_who.insert(self.fold(channel));
        self.send_line(line);
    }

    /// Whether a `WHO` reply is an answer to the one sent on joining.
    ///
    /// A reply naming any other channel is the server answering somebody who
    /// typed a `WHO`, and goes to the server tab where a typed one has always
    /// printed.
    pub(super) fn asked_who(&self, channel: &str) -> bool {
        self.pending_who.contains(&self.fold(channel))
    }

    /// What a `WHO` said about one member, folded into the one already held.
    ///
    /// Never a new member. `NAMES` is the roster and arrives first, so a reply
    /// about somebody outside it has nowhere to go, and the whole run is drawn
    /// once at `315` rather than a member at a time: a channel with a thousand
    /// people in it is a thousand replies, and each of them an event of its own
    /// would be a join that redrew the member list a thousand times.
    pub(super) fn take_who(&mut self, reply: who::Reply) {
        let key = self.fold(&reply.channel);
        let folded = self.fold(&reply.nick);
        let Some(member) = self
            .channels
            .get_mut(&key)
            .and_then(|channel| channel.members.get_mut(&folded))
        else {
            return;
        };
        match reply.away {
            // A `WHO` says whether somebody is away and never why, so a reason
            // an `AWAY` already gave is kept rather than blanked to an away
            // with nothing on it. `Some("")` is what the member list already
            // draws as away with no reason given.
            Some(true) => {
                member.away.get_or_insert_with(String::new);
            }
            Some(false) => member.away = None,
            None => {}
        }
        // Two different silences: a reply that had no account field states
        // nothing about one, and a plain `WHO` never has one, so an account an
        // `extended-join` gave outlives a server with no `WHOX`.
        if let Some(account) = reply.account {
            member.account = account;
        }
        if let Some(realname) = reply.realname {
            member.realname = Some(realname);
        }
    }

    pub(super) fn on_end_of_who(&mut self, channel: String) {
        let key = self.fold(&channel);
        self.pending_who.remove(&key);
        self.emit_members(&key);
    }

    pub(super) fn handle_join(&mut self, message: &Message) {
        let Some(name) = message.param(0).map(str::to_string) else {
            return;
        };
        let sender = self.sender_of(message);
        let key = self.fold(&name);
        // `extended-join` adds the account and the real name.
        let account = message
            .param(1)
            .filter(|account| *account != "*" && !account.is_empty())
            .map(str::to_string)
            .or(sender.account.clone());
        let realname = message
            .param(2)
            .filter(|realname| !realname.trim().is_empty())
            .map(str::to_string);

        if sender.is_self {
            self.user = sender.user.clone().or(self.user.clone());
            self.host = sender.host.clone().or(self.host.clone());
            self.actions.push(Action::ChannelKey {
                channel: name.clone(),
                key: self.channel_keys.get(&key).cloned(),
            });
            let channel = self.channel_entry(&key, &name);
            channel.joined = true;
            channel.rejoin = true;
            channel.members.clear();
            self.send_command("MODE", &[&name]);
            self.ask_who(&name);
            self.actions
                .push(Action::Remember(OpenTarget::Channel(name.clone())));
            self.backfill(&name);
        } else {
            let nick = sender.nick.clone();
            let member = MemberState {
                nick: nick.clone(),
                account,
                prefixes: Vec::new(),
                away: None,
                realname,
            };
            let folded = self.fold(&nick);
            self.channel_entry(&key, &name)
                .members
                .insert(folded.clone(), member);
            self.emit_member(&key, &folded);
        }

        let text = format!("{} joined {name}", sender.nick);
        let chat = self.chat_message(message, &name, MessageKind::Join, text);
        self.append(chat);
        self.emit_channel(&key);
    }

    pub(super) fn handle_part(&mut self, message: &Message) {
        let Some(name) = message.param(0).map(str::to_string) else {
            return;
        };
        let sender = self.sender_of(message);
        let key = self.fold(&name);
        let reason = message.param(1).unwrap_or_default().to_string();
        let text = match reason.is_empty() {
            true => format!("{} left {name}", sender.nick),
            false => format!("{} left {name} — {reason}", sender.nick),
        };
        let chat = self.chat_message(message, &name, MessageKind::Part, text);
        self.append(chat);

        if sender.is_self {
            if let Some(channel) = self.channels.get_mut(&key) {
                channel.joined = false;
                channel.rejoin = false;
                channel.members.clear();
            }
            // The tab stays for this session, but a channel the user walked
            // out of is not one to walk back into on the next launch.
            self.actions.push(Action::Forget(name.clone()));
            self.emit_channel(&key);
        } else {
            self.remove_member(&key, &sender.nick);
            self.emit_channel(&key);
        }
    }

    pub(super) fn handle_quit(&mut self, message: &Message) {
        let sender = self.sender_of(message);
        let reason = message.param(0).unwrap_or_default().to_string();
        let text = match reason.is_empty() {
            true => format!("{} quit", sender.nick),
            false => format!("{} quit — {reason}", sender.nick),
        };

        let folded = self.fold(&sender.nick);
        let shared: Vec<(String, String)> = self
            .channels
            .iter()
            .filter(|(_, channel)| channel.members.contains_key(&folded))
            .map(|(key, channel)| (key.clone(), channel.name.clone()))
            .collect();

        for (key, name) in shared {
            let chat = self.chat_message(message, &name, MessageKind::Quit, text.clone());
            self.append(chat);
            self.remove_member(&key, &sender.nick);
            self.emit_channel(&key);
        }
        if let Some(query) = self.queries.get_mut(&folded) {
            query.online = false;
            self.emit_query(&folded);
        }
    }

    pub(super) fn handle_kick(&mut self, message: &Message) {
        let (Some(name), Some(nick)) = (
            message.param(0).map(str::to_string),
            message.param(1).map(str::to_string),
        ) else {
            return;
        };
        let sender = self.sender_of(message);
        let key = self.fold(&name);
        let reason = message.param(2).unwrap_or_default().to_string();
        let text = match reason.is_empty() {
            true => format!("{} kicked {nick} from {name}", sender.nick),
            false => format!("{} kicked {nick} from {name} — {reason}", sender.nick),
        };
        let chat = self.chat_message(message, &name, MessageKind::Kick, text);
        self.append(chat);

        if self.is_me(&nick) {
            // Being kicked is being told to leave, so the next reconnect does
            // not walk back in.
            if let Some(channel) = self.channels.get_mut(&key) {
                channel.joined = false;
                channel.rejoin = false;
                channel.members.clear();
            }
            self.actions.push(Action::Forget(name.clone()));
        } else {
            self.remove_member(&key, &nick);
        }
        self.emit_channel(&key);
    }

    pub(super) fn handle_nick(&mut self, message: &Message) {
        let Some(new_nick) = message.param(0).map(str::to_string) else {
            return;
        };
        let sender = self.sender_of(message);
        let old = self.fold(&sender.nick);
        // Read before the set moves below, so the line announcing the rename is
        // silenced under the name it was made from.
        let was_ignored = !sender.is_self && self.is_ignored(&sender.nick);
        let text = format!("{} is now known as {new_nick}", sender.nick);

        let shared: Vec<(String, String)> = self
            .channels
            .iter()
            .filter(|(_, channel)| channel.members.contains_key(&old))
            .map(|(key, channel)| (key.clone(), channel.name.clone()))
            .collect();

        for (key, name) in shared {
            let chat = self.chat_message(message, &name, MessageKind::Nick, text.clone());
            self.append(chat);
            if let Some(channel) = self.channels.get_mut(&key) {
                if let Some(mut member) = channel.members.remove(&old) {
                    let was = std::mem::replace(&mut member.nick, new_nick.clone());
                    let folded = self.isupport.casemapping.fold(&new_nick);
                    channel.members.insert(folded.clone(), member);
                    // The roster is a list of names, so re-keying it here is
                    // only half the change: without this the old name is left
                    // beside the new one, and the part or quit that follows
                    // names the new one and takes only that away.
                    self.emit(IrcxEvent::MemberRemoved {
                        network: self.config.network.clone(),
                        channel: name.clone(),
                        nick: was,
                    });
                    self.emit_member(&key, &folded);
                }
            }
            self.emit_channel(&key);
        }

        if let Some(mut query) = self.queries.remove(&old) {
            self.unmonitor(&old, &query.nick);
            // Before the nick is overwritten: the conversation is moved by the
            // name it was under, and this is the last place that holds it.
            let was = std::mem::replace(&mut query.nick, new_nick.clone());
            let folded = self.fold(&new_nick);
            self.queries.insert(folded.clone(), query);
            if let Some(newest) = self.archived.remove(&old) {
                self.archived.insert(folded.clone(), newest);
            }
            if let Some(marker) = self.read_markers.remove(&old) {
                self.read_markers.insert(folded.clone(), marker);
            }
            if let Some(unread) = self.unread_at.remove(&old) {
                self.unread_at.insert(folded.clone(), unread);
            }
            self.emit(IrcxEvent::QueryRenamed {
                network: self.config.network.clone(),
                from: was,
                to: new_nick.clone(),
            });
            self.emit_query(&folded);
            self.sync_monitor();
        }

        // An ignore a rename escapes is an ignore that stops working, and it
        // fails in the direction that puts somebody back in front of the reader
        // who asked not to hear from them.
        if was_ignored {
            self.ignore(&sender.nick, false);
            self.ignore(&new_nick, true);
        }

        if sender.is_self {
            self.nick = new_nick;
            self.emit(IrcxEvent::NetworkUpdated {
                network: self.snapshot(),
            });
        }
    }

    /// Somebody else's goes on their roster entry and draws no row: a name
    /// changing is not a thing that happened in the conversation. Your own is
    /// the sentence below, because you typed a command and it is the only
    /// answer you get.
    pub(super) fn handle_setname(&mut self, message: &Message) {
        let Some(realname) = message.param(0).map(str::to_string) else {
            return;
        };
        let sender = self.sender_of(message);
        if !sender.is_self {
            self.set_realname(&sender.nick, realname);
            return;
        }
        // Both, because they reach different distances: `config` is what
        // registers again on a reconnect inside this run, and the store is what
        // the next launch reads.
        self.config.realname = realname.clone();
        self.actions.push(Action::Realname {
            text: realname.clone(),
        });
        self.note(
            SERVER_TARGET,
            MessageKind::Client,
            format!("Your real name is now {realname}."),
        );
    }

    /// Somebody a mode was set on, named the way the roster names them.
    pub(super) fn member_sender(&self, nick: &str) -> Sender {
        Sender {
            nick: nick.to_string(),
            user: None,
            host: None,
            account: self.known_account(nick),
            is_self: self.is_me(nick),
        }
    }

    pub(super) fn handle_topic(&mut self, message: &Message) {
        let Some(name) = message.param(0).map(str::to_string) else {
            return;
        };
        let sender = self.sender_of(message);
        let topic = message.param(1).unwrap_or_default().to_string();
        let key = self.fold(&name);
        let text = match topic.is_empty() {
            true => format!("{} cleared the topic of {name}", sender.nick),
            false => format!("{} set the topic of {name} to {topic}", sender.nick),
        };

        let set_at = message.tag("time").map(str::to_string);
        let channel = self.channel_entry(&key, &name);
        channel.topic = (!topic.is_empty()).then(|| Topic {
            text: topic,
            set_by: Some(sender.nick.clone()),
            set_at,
        });

        let chat = self.chat_message(message, &name, MessageKind::Topic, text);
        self.append(chat);
        self.emit_channel(&key);
    }

    pub(super) fn handle_invite(&mut self, message: &Message) {
        let sender = self.sender_of(message);
        // An invitation is addressed to you by name, which is the thing an
        // ignore is for.
        if self.is_ignored(&sender.nick) {
            return;
        }
        let Some(channel) = message.params.last() else {
            return;
        };
        self.notice(
            Severity::Info,
            format!("{} invited you to {channel}", sender.nick),
            &message.raw,
        );
    }

    pub(super) fn remove_member(&mut self, key: &str, nick: &str) {
        let folded = self.fold(nick);
        let removed = self
            .channels
            .get_mut(key)
            .is_some_and(|channel| channel.members.remove(&folded).is_some());
        if removed {
            self.emit(IrcxEvent::MemberRemoved {
                network: self.config.network.clone(),
                channel: self.channel_name(key),
                nick: nick.to_string(),
            });
        }
    }

    pub(super) fn sort_member_prefixes(&mut self, key: &str, folded: &str) {
        let ranks: Vec<(String, usize)> = self
            .isupport
            .prefixes
            .iter()
            .enumerate()
            .map(|(rank, (_, prefix))| (prefix.to_string(), rank))
            .collect();
        if let Some(member) = self
            .channels
            .get_mut(key)
            .and_then(|channel| channel.members.get_mut(folded))
        {
            member.prefixes.sort_by_key(|prefix| {
                ranks
                    .iter()
                    .find(|(known, _)| known == prefix)
                    .map(|(_, rank)| *rank)
                    .unwrap_or(usize::MAX)
            });
        }
    }
}
