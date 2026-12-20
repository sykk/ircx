//! Messages in and out: PRIVMSG and NOTICE, delivery, redaction, TAGMSG, batches.

use super::*;

impl SessionState {
    pub(super) fn handle_privmsg(&mut self, message: &Message, command: &str) {
        let Some(raw_target) = message.param(0) else {
            return;
        };
        // A STATUSMSG target is the channel, spoken to a slice of it: `@#chan`
        // reaches the ops of `#chan`. Filed under the channel — classified by
        // first character it read as a nick, so every ops broadcast opened a
        // query on whoever sent it, and `Remember` kept the query across
        // restarts.
        let raw_target = self
            .isupport
            .statusmsg_channel(raw_target)
            .unwrap_or(raw_target);
        let Some(body) = message.param(1) else { return };
        let sender = self.sender_of(message);

        // Before anything this line would make the client do. Dropping it in
        // `append` would still open a query on the person, mark them online
        // and answer their CTCP — an ignore that replies is not one.
        if !sender.is_self && self.is_ignored(&sender.nick) {
            return;
        }

        // Our own echo of a private message names the other side, not us.
        let mut target = match self.isupport.is_channel(raw_target) || sender.is_self {
            true => raw_target.to_string(),
            false => sender.nick.clone(),
        };

        if self.isupport.is_channel(&target) {
            target = self.canonical(&target);
        }

        // Before the delivery and echo handling below, which are about a line
        // being drawn. A DCC handshake is answered rather than drawn, and the
        // one part of it that is drawn draws itself, because the row has to be
        // named by the transfer it announces.
        //
        // Our own handshake comes back on a server with `echo-message` and is
        // dropped here rather than falling through: nothing this client sent
        // needs answering, and the line below would otherwise put a row saying
        // the reader had asked themselves for a CTCP into every conversation a
        // file was ever offered in.
        #[cfg(feature = "dcc")]
        if let Some((request, args)) = text::ctcp(body) {
            if request.eq_ignore_ascii_case("DCC") && command == "PRIVMSG" {
                if sender.is_self {
                    return;
                }
                self.touch_query(&target, sender.account.clone());
                let target = self.canonical(&target);
                self.mark_online(&target);
                self.handle_dcc(message, &sender, &target, args);
                return;
            }
        }

        let (kind, text) = match text::ctcp(body) {
            Some(("ACTION", action)) => (MessageKind::Action, action.to_string()),
            Some((request, args)) => self.handle_incoming_ctcp(&sender, command, request, args),
            None if command == "NOTICE" => (MessageKind::Notice, body.to_string()),
            None => (MessageKind::Privmsg, body.to_string()),
        };

        if let Some(label) = message.tag("label").map(str::to_string) {
            if self.deliver(message, Some(&label), &target, &text) {
                return;
            }
        }
        if sender.is_self
            && self.caps.is_enabled("echo-message")
            && self.deliver(message, None, &target, &text)
        {
            return;
        }

        // A notice from the server itself belongs in the network tab rather
        // than in a query with a hostname for a nick.
        if !matches!(message.prefix, Some(Prefix::User { .. }))
            && !self.isupport.is_channel(&target)
        {
            target = SERVER_TARGET.to_string();
        }

        if !self.isupport.is_channel(&target) && target != SERVER_TARGET {
            self.touch_query(&target, sender.account.clone());
            // After `touch_query`, so a first sighting names the conversation
            // and every later one is filed under that name rather than under
            // its own casing.
            target = self.canonical(&target);
            // Hearing from somebody is the only evidence this client gets that
            // they came back. Our own echo is not: sending to a nick says
            // nothing about whether anyone is there to read it.
            if !sender.is_self {
                self.mark_online(&target);
            }
        }
        let chat = self.chat_message(message, &target, kind, text);
        self.append(chat);
    }

    /// The transport has written every line up to `mark`. Anything waiting on
    /// one of them is on the socket now, which is as much as a server without
    /// `echo-message` will ever tell us: there, `Sent` is where it stops.
    pub fn on_written(&mut self, mark: u64) -> Vec<Action> {
        if mark <= self.written {
            return Vec::new();
        }
        let echoes = self.caps.is_enabled("echo-message");
        let mut settled = Vec::new();
        self.pending.retain_mut(|pending| {
            if pending.ticket <= self.written || pending.ticket > mark {
                return true;
            }
            pending.message.delivery = Delivery::Sent;
            settled.push(pending.message.clone());
            echoes
        });
        self.written = mark;
        for message in settled {
            self.emit(IrcxEvent::MessageUpdated {
                message: Box::new(message),
            });
        }
        self.drain()
    }

    /// Fails every message whose line never reached the socket. A connection
    /// that ends takes the queue behind it with it, and the alternative to
    /// saying so is a message that sits at `Pending` for the rest of the
    /// session. What was written stays written: an echo that will now never
    /// arrive does not unsend it.
    pub(super) fn abandon_unwritten(&mut self) {
        let written = self.written;
        let stranded: Vec<PendingSend> = self
            .pending
            .drain(..)
            .filter(|pending| pending.ticket > written)
            .collect();
        // The same words a refused command uses, because it is the same fact.
        // It covers both ways a line is stranded: the connection ended under
        // it, and there was never one to begin with.
        let reason = format!("not connected to {}", self.network_name());
        for mut pending in stranded {
            pending.message.delivery = Delivery::Failed(reason.clone());
            self.emit(IrcxEvent::MessageUpdated {
                message: Box::new(pending.message),
            });
        }
    }

    /// A numeric answering a line this client labelled, where that line is
    /// something the reader said.
    ///
    /// `labeled-response` exists so that a server's answer names the message it
    /// belongs to, and an error wearing a send's label is that send being
    /// refused. What never arrives in that case is the echo — the terminal
    /// state — so without this the optimistic copy sits at `Sent` for the rest
    /// of the session, drawn exactly like a message that was delivered (#592).
    ///
    /// Only where the echo is what settles a send: without `echo-message`,
    /// `on_written` drops the pending copy at the socket, so by the time a
    /// refusal arrives there is nothing left to fail and the row keeps the
    /// state the write gave it.
    pub(super) fn fail_labelled_send(&mut self, code: u16, message: &Message) -> bool {
        // A send that succeeds is answered by its echo, so a numeric under its
        // label is a refusal. Errors only all the same: the client is claiming
        // a message was not delivered, and it says that on the evidence of a
        // server saying something went wrong rather than on a label alone.
        if !(400..600).contains(&code) {
            return false;
        }
        let Some(label) = message.tag("label") else {
            return false;
        };
        let Some(index) = self
            .pending
            .iter()
            .position(|pending| pending.label.as_deref() == Some(label))
        else {
            return false;
        };

        // The server's own sentence, past the first parameter, which is our
        // nick. `MessageRow` draws it as `Not sent — {reason}` beside the retry
        // it already offers a failed run.
        let reason = message
            .params
            .get(1..)
            .and_then(<[String]>::last)
            .filter(|reason| !reason.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| format!("{} would not take it", self.network_name()));

        let mut refused = self.pending.remove(index).message;
        refused.delivery = Delivery::Failed(reason);
        self.emit(IrcxEvent::MessageUpdated {
            message: Box::new(refused),
        });
        true
    }

    /// Matches a server echo to the optimistic copy already on screen. The id
    /// stays the local one so the frontend can find the message it drew, which
    /// leaves the echo's tags to carry the server's `msgid`. Something has to:
    /// it is what a later history replay of this message is recognised by, and
    /// without it the user's own history comes back doubled.
    pub(crate) fn deliver(
        &mut self,
        echo: &Message,
        label: Option<&str>,
        target: &str,
        text: &str,
    ) -> bool {
        let found = self.pending.iter().position(|pending| match label {
            Some(label) => pending.label.as_deref() == Some(label),
            None => {
                self.isupport
                    .casemapping
                    .equal(&pending.message.target, target)
                    && pending.message.text == text
            }
        });
        let Some(index) = found else { return false };

        let mut message = self.pending.remove(index).message;
        message.delivery = Delivery::Delivered;
        message.tags = echo.tags.clone();
        message.raw = echo.raw.clone();
        if let Some(time) = echo.tag("time").filter(|time| !time.is_empty()) {
            message.timestamp = time.to_string();
            message.timestamp_is_local = false;
        }
        self.emit(IrcxEvent::MessageUpdated {
            message: Box::new(message),
        });
        true
    }

    /// Somebody withdrew a message.
    ///
    /// ```text
    /// :nick!user@host REDACT <target> <msgid> [:<reason>]
    /// ```
    ///
    /// Passed on as a delta rather than acted on here, which is what a
    /// reaction does and for the same reason: the id may name a message this
    /// session never held — one from before it connected, or one already paged
    /// out of the window — and the window and the archive each apply it to
    /// what they have.
    ///
    /// The reason is read and dropped. It is written by whoever asked for the
    /// redaction, about a message that is being taken away, and showing it
    /// would be this client repeating one person's words about another's under
    /// the row where the other's used to be.
    pub(super) fn handle_redact(&mut self, message: &Message) {
        let sender = self.sender_of(message);
        let Some(raw_target) = message.param(0) else {
            return;
        };
        let Some(msgid) = message.param(1) else {
            return;
        };
        // As in `handle_privmsg`: `@#chan` is the channel, not a query with
        // whoever typed into it.
        let raw_target = self
            .isupport
            .statusmsg_channel(raw_target)
            .unwrap_or(raw_target);
        let target = match self.isupport.is_channel(raw_target) {
            true => raw_target.to_string(),
            // A redaction in a query names us as the target, so the
            // conversation it belongs to is the person who sent it.
            false => match sender.is_self {
                true => raw_target.to_string(),
                false => sender.nick.clone(),
            },
        };

        self.emit(IrcxEvent::MessageRedacted {
            network: self.config.network.clone(),
            target,
            message: msgid.to_string(),
            by: sender.nick.clone(),
        });
    }

    pub(super) fn handle_tagmsg(&mut self, message: &Message) {
        let sender = self.sender_of(message);
        if !sender.is_self && self.is_ignored(&sender.nick) {
            return;
        }
        let Some(raw_target) = message.param(0) else {
            return;
        };
        // As in `handle_privmsg`: `@#chan` is the channel, not a query with
        // whoever typed into it.
        let raw_target = self
            .isupport
            .statusmsg_channel(raw_target)
            .unwrap_or(raw_target);
        let target = if self.isupport.is_channel(raw_target) {
            raw_target.to_string()
        } else {
            sender.nick.clone()
        };

        // Not your own, which `echo-message` sends straight back: the indicator
        // exists to say somebody else is about to speak, and a reader told they
        // are typing learns nothing. A second session of the same account types
        // under this nick too, and is the same answer for the same reason.
        //
        // The reaction below keeps its echo. That one is a fact about a message
        // — the chip belongs under it whoever added it — and the local copy
        // `react` emits is the same event arriving twice rather than a claim
        // about somebody's hands.
        if let Some(state) = message
            .tag("+typing")
            .or_else(|| message.tag("typing"))
            .filter(|_| !sender.is_self)
        {
            self.emit(IrcxEvent::TypingChanged {
                network: self.config.network.clone(),
                target: target.clone(),
                nick: sender.nick.clone(),
                active: state.eq_ignore_ascii_case("active"),
            });
        }

        // A reaction means nothing apart from the message it answers, which is
        // why the specification makes `+reply` mandatory alongside it. A line
        // without one names nothing and is dropped.
        if let Some((emoji, active)) = crate::message::reaction(message) {
            if let Some(id) = crate::message::reply_to(message) {
                self.emit(IrcxEvent::ReactionChanged {
                    network: self.config.network.clone(),
                    target,
                    message: id,
                    nick: self.canonical_nick(&sender.nick),
                    emoji,
                    active,
                });
            }
        }
    }

    pub(super) fn handle_batch(&mut self, message: &Message) {
        let Some(reference) = message.param(0) else {
            return;
        };
        // strip_prefix rather than split_at: an empty or non-ASCII reference
        // is the server's to send, and slicing it would panic the task.
        if let Some(reference) = reference.strip_prefix('+') {
            let kind = message.param(1).unwrap_or_default().to_string();
            let target = message.param(2).map(str::to_string);
            let label = message.tag("label").map(str::to_string);
            self.open_batch(reference, kind, target, label, message.clone());
        } else if let Some(reference) = reference.strip_prefix('-') {
            self.close_batch(reference);
        }
    }
}
