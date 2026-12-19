//! Numeric replies: welcome, ISUPPORT, topics, WHOIS and WHOWAS, LIST, nick refusals.

use super::*;

impl SessionState {
    pub(super) fn handle_numeric(&mut self, code: u16, message: &Message) {
        // An answer to a typing notification is not an answer to the reader,
        // and the label is what says which it is: a moderated channel refuses
        // the notification the composer sends as they type, and `404` was being
        // described as their message having been refused — twice a line, before
        // they had sent one (#591).
        //
        // Only what this client labelled is claimed here. Without
        // `labeled-response` a typing notification carries no label, nothing
        // can be matched to it, and the sentence stays as it was.
        if message
            .tag("label")
            .is_some_and(|label| self.was_typing_notification(label))
        {
            return;
        }

        // A refusal wearing a send's label belongs on the message it refuses,
        // where the row draws the reason and offers the retry. It is not also a
        // system row: that is the same sentence twice in one conversation, the
        // second time detached from the line it is about — and where the
        // message is a query's, the system row went to the server tab instead,
        // so the conversation it failed in said nothing at all.
        if self.fail_labelled_send(code, message) {
            return;
        }

        // The first parameter of a numeric is our own nick; nothing below
        // wants it. Borrowed, not cloned: a /list is tens of thousands of
        // numerics through here.
        let params = message.params.get(1..).unwrap_or_default();

        // A whois nobody typed answers a panel rather than the server tab.
        // What is wanted out of it is taken before this returns.
        if self.quiet_whois(code, params) {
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
            // The two numerics a whois and a whowas share. Inside a block they
            // are about somebody who has gone, and the whois sentence for `312`
            // would say they are connected.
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
            // failure declared. Registered, each describes a failed rename and
            // falls through to the numeric's own sentence.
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
                // overwrites what the client knows. Refusing to set the account
                // outside SASL would leave everybody who identifies by hand
                // reading "not signed in" while signed in; carrying the refusal
                // forward says both true things instead. #390.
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
        //
        // It did not, and `/msg nickserv identify …` — the commonest line
        // anybody puts here — went out as a literal `MSG`, which is not an IRC
        // command. Libera answered 421 and the identify never happened. #269.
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
    ///
    /// Nobody joins a query — it exists because somebody spoke — so a private
    /// message sent while ircx was closed leaves nothing to ask about, and
    /// #220's on-join backfill never reaches it. This is the one request that
    /// can find it. #237.
    ///
    /// Only with an archive to ask from. Without one there is no gap, only a
    /// server's whole memory, and opening a conversation for everybody who ever
    /// messaged this nick is not what "what did I miss" means.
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
    /// the connection went away. A channel joined by hand is remembered for the
    /// session only: `autojoin` is a saved preference and a dropped socket is
    /// not the user editing it.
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
        // An `autojoin` entry gets one too: the saved list is names alone, and
        // a channel named in both is still the channel with the key.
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
        // `archived` and `gap_fills` key on the same folded names — `restore`
        // seeds them under the default fold before any 005 exists — but hold
        // no original name to re-fold. The conversations supply it: every
        // watermark belongs to one, and its value carries the name as spelt.
        // Left under the old keys, a restored conversation's watermark was
        // never found again — backfill saw no `since`, asked LATEST, and the
        // gap-versus-first-sight distinction (#223) collapsed to first sight.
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
    ///
    /// `265` arrives as `2283 2496 :Current local users 2283, max 2496`, and
    /// joining the parameters onto the sentence prints every number twice:
    /// `2283 2496 Current local users 2283, max 2496`.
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
    ///
    /// Every whois numeric names the person it is about in its first parameter,
    /// which is what identifies the block without listing the numerics a server
    /// might answer with — `671` and `378` and whatever else it has. `318` ends
    /// it. A server that answers a whois without one leaves the nick in the set
    /// and goes on swallowing numerics about that person; nothing else gets in
    /// there, because only a reader opening an inspector puts a name in it.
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
    ///
    /// Written apart from `on_whois` rather than beside it because two of these
    /// numerics are the whois ones over again and say the opposite here. The
    /// tense is the whole difference a reader needs: `was`, and where they were
    /// last seen.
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

    /// `369`. Libera answers a nickname it has never heard of with this and
    /// nothing else — no `406` anywhere — so the end of the block is the only
    /// place that can speak for one nothing came under, and a command that
    /// answers with silence looks like one that failed.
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

    /// What both ways of saying "never heard of them" come out as. A server
    /// keeps its record for a while and then drops it, so this is about what
    /// the server still holds rather than about who ever existed.
    pub(super) fn forgotten(&self, who: &str) -> String {
        format!("{} remembers no nickname `{who}`", self.network_name())
    }

    /// A WHOIS reply, in a sentence rather than in the order it arrived.
    ///
    /// Every one of these puts its data before the server's trailing text, so
    /// the fallback every unhandled numeric takes — join the parameters, append
    /// the trailing — reads backwards. `330` came out as `syk brandn is logged
    /// in as`, and `317` as `syk 477 1785604113 seconds idle, signon time`: two
    /// unlabelled numbers, one of them a unix timestamp.
    ///
    /// Written here rather than in `numeric::describe` because the idle reply
    /// needs the same clock `on_topic_who_time` uses, and because these read as
    /// a block and are easier to keep consistent in one place.
    ///
    /// Anything not listed is left to the server's own words, which is the
    /// right answer where the trailing text is already the whole sentence:
    /// `671` says "is using a secure connection" and needs nothing from us.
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
    ///
    /// The seconds are turned into the same RFC 3339 the live path stores from
    /// the `time` tag. They were kept as the raw epoch before, so one field
    /// held two formats and whichever drew it would have shown a number half
    /// the time.
    pub(super) fn on_topic_who_time(&mut self, params: &[String]) {
        let Some(name) = params.first() else { return };
        let key = self.fold(name);
        // Ergo sends the whole `nick!user@host` here and Libera sends a bare
        // nick. The specification says "nick"; a mask in a sentence a person
        // reads is noise either way.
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
    /// stripped by the numeric dispatch — so the channel is the first parameter
    /// here, not the second.
    ///
    /// Collected rather than shown: the user asked to find a channel, not to
    /// read tens of thousands of lines.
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

    /// `323`. The whole list goes at once, which is the difference between one
    /// event and one per channel.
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
