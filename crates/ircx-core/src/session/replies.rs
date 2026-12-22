//! Numeric replies: welcome, ISUPPORT, topics, WHOIS and WHOWAS, LIST, nick refusals.

use super::*;

impl SessionState {
    pub(super) fn handle_numeric(&mut self, code: u16, message: &Message) {
        // An answer to a typing notification is not an answer to the reader,
        // and the label is what says which it is.
        if message
            .tag("label")
            .is_some_and(|label| self.was_typing_notification(label))
        {
            return;
        }

        // A refusal wearing a send's label belongs on the message it refuses,
        // where the row draws the reason and offers the retry.
        if self.fail_labelled_send(code, message) {
            return;
        }

        // The first parameter of a numeric is our own nick; nothing below wants
        // it.
        let params = message.params.get(1..).unwrap_or_default();

        // A whois nobody typed answers a panel rather than the server tab.
        if self.quiet_whois(code, params) {
            return;
        }

        if self.on_metadata_numeric(code, params) {
            return;
        }

        match code {
            RPL_WELCOME => self.on_welcome(message),
            RPL_ISUPPORT => {
                let tokens = params.split_last().map_or(&[][..], |(_, tokens)| tokens);
                self.apply_isupport(tokens);
            }
            RPL_LISTSTART => self.listing.clear(),
            RPL_LIST => self.on_list_reply(params),
            RPL_LISTEND => self.on_list_end(),
            RPL_NAMREPLY => self.on_names(params),
            RPL_ENDOFNAMES => self.on_end_of_names(params),
            RPL_WHOREPLY => match who::reply(params) {
                Some(reply) if self.asked_who(&reply.channel) => self.take_who(reply),
                _ => self.on_other_numeric(code, params, message),
            },
            RPL_WHOSPCRPL => match who::whox_reply(params) {
                Some(reply) if self.asked_who(&reply.channel) => self.take_who(reply),
                _ => self.on_other_numeric(code, params, message),
            },
            RPL_ENDOFWHO => match params.first() {
                Some(name) if self.asked_who(name) => self.on_end_of_who(name.clone()),
                _ => self.on_other_numeric(code, params, message),
            },
            RPL_TOPIC => self.on_topic_reply(params),
            RPL_NOTOPIC => self.on_no_topic(params),
            RPL_TOPICWHOTIME => self.on_topic_who_time(params),
            RPL_CREATIONTIME => {}
            RPL_LOCALUSERS | RPL_GLOBALUSERS => self.server_sentence(message),
            RPL_WHOWASUSER | ERR_WASNOSUCHNICK => self.on_whowas(code, params, message),
            RPL_ENDOFWHOWAS => self.on_end_of_whowas(params, message),
            // The two numerics a whois and a whowas share.
            RPL_WHOISSERVER | RPL_WHOISACTUALLY if self.inside_a_whowas(params) => {
                self.on_whowas(code, params, message)
            }
            RPL_WHOISUSER | RPL_WHOISSERVER | RPL_WHOISIDLE | RPL_WHOISCHANNELS
            | RPL_WHOISACCOUNT => self.on_whois(code, params, message),
            RPL_CHANNELMODEIS => self.on_channel_modes(params),
            RPL_BANLIST => self.on_mode_list(ModeList::Ban, params, message),
            RPL_EXCEPTLIST => self.on_mode_list(ModeList::Exception, params, message),
            RPL_INVITELIST => self.on_mode_list(ModeList::Invite, params, message),
            RPL_ENDOFBANLIST => self.on_end_of_mode_list(ModeList::Ban, params, message),
            RPL_ENDOFEXCEPTLIST => self.on_end_of_mode_list(ModeList::Exception, params, message),
            RPL_ENDOFINVITELIST => self.on_end_of_mode_list(ModeList::Invite, params, message),
            RPL_QUIETLIST => match without_mode_letter(params, 'q') {
                Some(params) => self.on_mode_list(ModeList::Quiet, &params, message),
                None => self.on_other_numeric(code, params, message),
            },
            RPL_ENDOFQUIETLIST => match without_mode_letter(params, 'q') {
                Some(params) => self.on_end_of_mode_list(ModeList::Quiet, &params, message),
                None => self.on_other_numeric(code, params, message),
            },
            RPL_AWAY => self.on_away_reply(params),
            RPL_MONONLINE => self.on_monitor_status(params, true),
            RPL_MONOFFLINE => self.on_monitor_status(params, false),
            ERR_NICKNAMEINUSE => self.on_nick_refused(params, message, "is taken"),
            // As final as 433 while registering: without the same fallback the
            // session sat at `Registering` forever, no alternate tried and no
            // failure declared.
            ERR_ERRONEUSNICKNAME if !self.registered => {
                self.on_nick_refused(params, message, "was not accepted")
            }
            ERR_NICKCOLLISION if !self.registered => {
                self.on_nick_refused(params, message, "collided with another server")
            }
            ERR_UNAVAILRESOURCE if !self.registered => {
                self.on_nick_refused(params, message, "is briefly held")
            }
            RPL_LOGGEDIN => {
                let account = params.get(1).cloned().unwrap_or_default();
                self.account = Some(account.clone());
                // 900 arrives for a NickServ login as readily as for SASL, so
                // this is the one place a login the client had no part in
                // overwrites what the client knows.
                let refused = match &self.sasl {
                    SaslStatus::Failed { message } => Some(message.clone()),
                    _ => None,
                };
                self.set_sasl(SaslStatus::Authenticated { account, refused });
            }
            RPL_SASLSUCCESS => self.end_negotiation(),
            ERR_SASLFAIL | ERR_SASLTOOLONG | ERR_SASLABORTED | ERR_NICKLOCKED => {
                let reason = params.last().cloned().unwrap_or_default();
                self.abort_sasl(self.sasl_refused(&reason));
            }
            ERR_SASLALREADY => self.end_negotiation(),
            RPL_SASLMECHS => {
                let list = params.first().cloned().unwrap_or_default();
                self.fail_sasl(format!(
                    "{} accepts only these SASL mechanisms: {list}",
                    self.network_name()
                ));
                self.end_negotiation();
            }
            _ => self.on_other_numeric(code, params, message),
        }
    }

    pub(super) fn on_welcome(&mut self, message: &Message) {
        self.registered = true;
        if let Some(nick) = message.param(0) {
            self.nick = nick.to_string();
        }
        self.set_status(ConnectionStatus::Connected);
        self.emit(IrcxEvent::NetworkUpdated {
            network: self.snapshot(),
        });
        self.server_words(SERVER_TARGET, message);
        self.follow_idle();

        if self.config.sasl.is_some() && !matches!(self.sasl, SaslStatus::Authenticated { .. }) {
            let name = self.network_name().to_string();
            self.notice(
                Severity::Warning,
                format!("Connected to {name} without authenticating"),
                "",
            );
        }

        // A command ircx answers itself means here what it means in the
        // composer, and everything else is still a protocol line to send.
        for command in self.config.connect_commands.clone() {
            match crate::dispatch::connect_builtin(&command) {
                Some(input) => {
                    self.dispatch(SERVER_TARGET, &input, None);
                }
                None => match crate::dispatch::connect_command(&command) {
                    Some(line) => {
                        self.send_line(line);
                    }
                    None => debug!(command, "skipped an unsendable connect command"),
                },
            }
        }
        for (channel, key) in self.channels_to_join() {
            self.send_join(&channel, key.as_deref());
        }
        self.sync_monitor();
        self.request_query_markers();
        self.find_missed_queries();
    }

    /// Asks which conversations were spoken in while this client was away.
    pub(super) fn find_missed_queries(&mut self) {
        if !self.caps.is_enabled("draft/chathistory") {
            return;
        }
        let Some(since) = self.away_since.clone() else {
            return;
        };
        if let Some(line) = history::targets(&since, &crate::message::now()) {
            self.send_line(line);
        }
    }

    /// The network's `autojoin`, then whatever the user had joined by hand when
    /// the connection went away.
    pub(super) fn channels_to_join(&self) -> Vec<(String, Option<String>)> {
        let mut names: Vec<String> = self
            .config
            .autojoin
            .iter()
            .map(|channel| channel.trim().to_string())
            .filter(|channel| !channel.is_empty())
            .collect();

        let mut rejoin: Vec<String> = self
            .channels
            .values()
            .filter(|channel| channel.rejoin)
            .map(|channel| channel.name.clone())
            .collect();
        rejoin.sort();

        for name in rejoin {
            if !names.iter().any(|held| self.fold(held) == self.fold(&name)) {
                names.push(name);
            }
        }
        // The key each one was joined with, where this session still knows it.
        names
            .into_iter()
            .map(|name| {
                let key = self.channel_keys.get(&self.fold(&name)).cloned();
                (name, key)
            })
            .collect()
    }

    pub(super) fn apply_isupport(&mut self, tokens: &[String]) {
        let previous = self.isupport.casemapping;
        self.isupport.apply(tokens);
        if previous != self.isupport.casemapping {
            self.rekey(previous);
        }
        self.sync_monitor();
    }

    /// Keys are folded names, so a late `CASEMAPPING` invalidates every one of
    /// them.
    pub(super) fn rekey(&mut self, previous: CaseMapping) {
        let channels = std::mem::take(&mut self.channels);
        self.channels = channels
            .into_values()
            .map(|channel| (self.fold(&channel.name), channel))
            .collect();
        let queries = std::mem::take(&mut self.queries);
        self.queries = queries
            .into_values()
            .map(|query| (self.fold(&query.nick), query))
            .collect();
        let monitored = std::mem::take(&mut self.monitored);
        self.monitored = monitored
            .into_values()
            .map(|nick| (self.fold(&nick), nick))
            .collect();
        let watch_status = std::mem::take(&mut self.watch_status);
        self.watch_status = self
            .watched
            .iter()
            .filter_map(|nick| {
                watch_status
                    .get(&previous.fold(nick))
                    .copied()
                    .map(|online| (self.fold(nick), online))
            })
            .collect();
        // `archived` and `gap_fills` key on the same folded names.
        let names: Vec<String> = self
            .channels
            .values()
            .map(|channel| channel.name.clone())
            .chain(self.queries.values().map(|query| query.nick.clone()))
            .collect();
        for name in names {
            let old = previous.fold(&name);
            let new = self.fold(&name);
            if old == new {
                continue;
            }
            if let Some(newest) = self.archived.remove(&old) {
                self.archived.insert(new.clone(), newest);
            }
            if let Some(pages) = self.gap_fills.remove(&old) {
                self.gap_fills.insert(new.clone(), pages);
            }
            if let Some(marker) = self.read_markers.remove(&old) {
                self.read_markers.insert(new.clone(), marker);
            }
            if let Some(unread) = self.unread_at.remove(&old) {
                self.unread_at.insert(new, unread);
            }
        }
    }

    /// The topic a channel already had, which arrives on every join.
    pub(super) fn on_topic_reply(&mut self, params: &[String]) {
        let (Some(name), Some(topic)) = (params.first(), params.get(1)) else {
            return;
        };
        let key = self.fold(name);
        let Some(channel) = self.channels.get_mut(&key) else {
            return;
        };
        channel.topic = Some(Topic {
            text: topic.clone(),
            set_by: None,
            set_at: None,
        });
        self.emit_channel(&key);
    }

    pub(super) fn on_no_topic(&mut self, params: &[String]) {
        let Some(name) = params.first() else { return };
        let key = self.fold(name);
        let Some(channel) = self.channels.get_mut(&key) else {
            return;
        };
        channel.topic = None;
        self.emit_channel(&key);
    }

    /// A numeric whose trailing text is already the whole sentence, and whose
    /// parameters are the same figures over again.
    pub(super) fn server_sentence(&mut self, message: &Message) {
        let Some(text) = message.params.last() else {
            return;
        };
        if text.trim().is_empty() {
            return;
        }
        let note = self.chat_message(message, SERVER_TARGET, MessageKind::Server, text.clone());
        self.append(note);
    }

    /// Whether this numeric belongs to a whois the reader did not type, and so
    /// is to be read rather than drawn.
    pub(super) fn quiet_whois(&mut self, code: u16, params: &[String]) -> bool {
        let Some(who) = params.first() else {
            return false;
        };
        let folded = self.fold(who);
        if !self.quiet_whois.contains(&folded) {
            return false;
        }
        match code {
            RPL_WHOISUSER => {
                if let Some(realname) = params.get(4).filter(|real| !real.trim().is_empty()) {
                    let realname = realname.clone();
                    self.set_realname(who, realname);
                }
            }
            // Swallowed with the rest of the block, so the panel would go on
            // saying "not identified" about somebody the server has just named.
            RPL_WHOISACCOUNT => {
                if let Some(account) = params.get(1).filter(|account| !account.is_empty()) {
                    let account = account.clone();
                    self.update_member(who, |member| {
                        match member.account.as_deref() == Some(account.as_str()) {
                            true => false,
                            false => {
                                member.account = Some(account.clone());
                                true
                            }
                        }
                    });
                }
            }
            RPL_ENDOFWHOIS => {
                self.quiet_whois.remove(&folded);
            }
            _ => {}
        }
        true
    }

    /// Whether a `WHOWAS` block is open for the nick this numeric names.
    pub(super) fn inside_a_whowas(&self, params: &[String]) -> bool {
        params
            .first()
            .is_some_and(|nick| self.whowas.contains(&self.fold(nick)))
    }

    /// A `WHOWAS` reply: what the server remembers of somebody who has gone.
    pub(super) fn on_whowas(&mut self, code: u16, params: &[String], message: &Message) {
        let Some(who) = params.first().cloned() else {
            return;
        };
        let sentence = match code {
            RPL_WHOWASUSER => {
                let user = params.get(1).map(String::as_str).unwrap_or("");
                let host = params.get(2).map(String::as_str).unwrap_or("");
                // The `*` between the host and the real name is a field no
                // server has ever used, which is why the name is fourth.
                let real = params.get(4).map(String::as_str).unwrap_or("");
                match real.trim().is_empty() || real.eq_ignore_ascii_case(&who) {
                    true => format!("{who} was {user}@{host}"),
                    false => format!("{who} was {user}@{host}, calling themselves {real}"),
                }
            }
            RPL_WHOISSERVER => {
                let server = params.get(1).map(String::as_str).unwrap_or("");
                // Libera puts a date a person can read here, ergo sends no
                // `312` at all, and the specification promises neither.
                let when = params.get(2).map(String::as_str).unwrap_or("");
                match when.trim().is_empty() {
                    true => format!("{who} was last seen on {server}"),
                    false => format!("{who} was last seen on {server}, {when}"),
                }
            }
            RPL_WHOISACTUALLY => {
                let host = params.get(1).map(String::as_str).unwrap_or("");
                format!("{who} was connecting from {host}")
            }
            ERR_WASNOSUCHNICK => self.forgotten(&who),
            _ => return,
        };
        self.whowas.insert(self.fold(&who));
        let note = self.chat_message(message, SERVER_TARGET, MessageKind::Server, sentence);
        self.append(note);
    }

    /// `369`.
    pub(super) fn on_end_of_whowas(&mut self, params: &[String], message: &Message) {
        let Some(who) = params.first().cloned() else {
            return;
        };
        if self.whowas.remove(&self.fold(&who)) {
            return;
        }
        let sentence = self.forgotten(&who);
        let note = self.chat_message(message, SERVER_TARGET, MessageKind::Server, sentence);
        self.append(note);
    }

    /// What both ways of saying "never heard of them" come out as.
    pub(super) fn forgotten(&self, who: &str) -> String {
        format!("{} remembers no nickname `{who}`", self.network_name())
    }

    /// A WHOIS reply, in a sentence rather than in the order it arrived.
    pub(super) fn on_whois(&mut self, code: u16, params: &[String], message: &Message) {
        let Some(who) = params.first() else { return };
        let sentence = match code {
            RPL_WHOISUSER => {
                let user = params.get(1).map(String::as_str).unwrap_or("");
                let host = params.get(2).map(String::as_str).unwrap_or("");
                let real = params.get(4).map(String::as_str).unwrap_or("");
                if !real.trim().is_empty() {
                    let (who, real) = (who.clone(), real.to_string());
                    self.set_realname(&who, real);
                }
                // Servers overwhelmingly set the realname to the nick, and
                // saying it twice in one line is noise.
                match real.is_empty() || real.eq_ignore_ascii_case(who) {
                    true => format!("{who} is {user}@{host}"),
                    false => format!("{who} is {user}@{host}, calling themselves {real}"),
                }
            }
            RPL_WHOISSERVER => {
                let server = params.get(1).map(String::as_str).unwrap_or("");
                let about = params.get(2).map(String::as_str).unwrap_or("");
                match about.is_empty() {
                    true => format!("{who} is connected to {server}"),
                    false => format!("{who} is connected to {server} ({about})"),
                }
            }
            RPL_WHOISIDLE => {
                let idle = params.get(1).and_then(|s| s.trim().parse::<i64>().ok());
                let since = params.get(2).and_then(|epoch| rfc3339(epoch));
                let signed_on = since.as_deref().and_then(readable);
                match (idle, signed_on) {
                    (Some(idle), Some(when)) => {
                        format!(
                            "{who} has been idle {}, and signed on {when}",
                            idle_for(idle)
                        )
                    }
                    (Some(idle), None) => format!("{who} has been idle {}", idle_for(idle)),
                    (None, Some(when)) => format!("{who} signed on {when}"),
                    (None, None) => return self.server_words(SERVER_TARGET, message),
                }
            }
            RPL_WHOISCHANNELS => {
                let channels = params.get(1).map(String::as_str).unwrap_or("");
                if channels.trim().is_empty() {
                    return;
                }
                let listed: Vec<&str> = channels.split_whitespace().collect();
                format!("{who} is in {}", listed.join(", "))
            }
            RPL_WHOISACCOUNT => {
                let account = params.get(1).map(String::as_str).unwrap_or("");
                if account.is_empty() {
                    return self.server_words(SERVER_TARGET, message);
                }
                format!("{who} is logged in as {account}")
            }
            _ => return self.server_words(SERVER_TARGET, message),
        };
        let note = self.chat_message(message, SERVER_TARGET, MessageKind::Server, sentence);
        self.append(note);
    }

    /// Who set that topic and when, which the server sends straight after it.
    pub(super) fn on_topic_who_time(&mut self, params: &[String]) {
        let Some(name) = params.first() else { return };
        let key = self.fold(name);
        // Ergo sends the whole `nick!user@host` here and Libera sends a bare
        // nick.
        let set_by = params
            .get(1)
            .map(|who| who.split('!').next().unwrap_or(who).to_string());
        let set_at = params.get(2).and_then(|epoch| rfc3339(epoch));
        let Some(channel) = self.channels.get_mut(&key) else {
            return;
        };
        if channel.topic.is_none() {
            return;
        }
        if let Some(topic) = channel.topic.as_mut() {
            topic.set_by.clone_from(&set_by);
            topic.set_at.clone_from(&set_at);
        }
        self.emit_channel(&key);
    }

    /// A NICK the server would not take, while registering: `what` is the
    /// refusal in words — taken, held, collided — and the answer to each is
    /// the next candidate.
    pub(super) fn on_nick_refused(&mut self, params: &[String], message: &Message, what: &str) {
        let taken = params.first().cloned().unwrap_or_default();
        let name = self.network_name().to_string();

        if self.registered {
            self.notice(
                Severity::Warning,
                format!("Nickname `{taken}` {what} on {name}"),
                &message.raw,
            );
            return;
        }

        match self.next_nick() {
            Some(next) => {
                self.notice(
                    Severity::Warning,
                    format!("Nickname `{taken}` {what} on {name} — trying `{next}`"),
                    &message.raw,
                );
                self.nick = next.clone();
                self.send_command("NICK", &[&next]);
            }
            None => {
                let message = format!(
                    "Every nickname configured for {name} is taken — edit the network and try again"
                );
                self.notice(Severity::Error, message.clone(), "");
                self.note(SERVER_TARGET, MessageKind::Client, message.clone());
                self.set_status(ConnectionStatus::Failed { message });
                self.actions.push(Action::Close);
            }
        }
    }

    pub(super) fn next_nick(&mut self) -> Option<String> {
        self.nick_attempt += 1;
        if let Some(alt) = self.config.alt_nicks.get(self.nick_attempt - 1) {
            return Some(alt.clone());
        }
        let suffix = self.nick_attempt - self.config.alt_nicks.len();
        (suffix <= 3).then(|| format!("{}{}", self.config.nick, "_".repeat(suffix)))
    }

    /// `322 <me> <channel> <users> :<topic>`, with the leading target already
    /// stripped by the numeric dispatch.
    pub(super) fn on_list_reply(&mut self, params: &[String]) {
        if self.listing.len() >= MAX_LISTING {
            return;
        }
        let Some(name) = params.first() else {
            return;
        };
        self.listing.push(ChannelListing {
            name: name.clone(),
            users: params.get(1).and_then(|n| n.parse().ok()).unwrap_or(0),
            topic: params.get(2).cloned().unwrap_or_default(),
        });
    }

    /// `323`.
    pub(super) fn on_list_end(&mut self) {
        let channels = std::mem::take(&mut self.listing);
        self.emit(IrcxEvent::ChannelsListed {
            network: self.config.network.clone(),
            truncated: channels.len() >= MAX_LISTING,
            channels,
        });
    }

    pub(super) fn on_other_numeric(&mut self, code: u16, params: &[String], message: &Message) {
        let name = self.network_name().to_string();
        match numeric::describe(code, params, &name) {
            Some((severity, sentence)) => {
                let target = params
                    .first()
                    .filter(|first| self.isupport.is_channel(first))
                    .filter(|first| self.channels.contains_key(&self.fold(first)))
                    .cloned()
                    .unwrap_or_else(|| SERVER_TARGET.to_string());
                self.notice(severity, sentence.clone(), &message.raw);
                let note = self.chat_message(message, &target, MessageKind::Server, sentence);
                self.append(note);
            }
            None => self.server_words(SERVER_TARGET, message),
        }
    }

    /// Numerics ircx has nothing better to say about keep the server's own
    /// wording rather than becoming a code the user has to look up.
    pub(super) fn server_words(&mut self, target: &str, message: &Message) {
        let text = message
            .params
            .iter()
            .skip(1)
            .cloned()
            .collect::<Vec<_>>()
            .join(" ");
        if text.trim().is_empty() {
            return;
        }
        let note = self.chat_message(message, target, MessageKind::Server, text);
        self.append(note);
    }
}
