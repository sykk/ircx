//! Sending lines, CTCP replies, labels and pending sends.

use super::*;

impl SessionState {
    /// Queues a line and returns the ticket it went out under, which is what
    /// `on_written` later reports back. Most callers have no message riding on
    /// the line and can drop it.
    pub(crate) fn send_line(&mut self, line: String) -> u64 {
        self.emit(IrcxEvent::RawLine {
            network: self.config.network.clone(),
            outgoing: true,
            line: redact(&line),
        });
        let ticket = self.next_ticket;
        self.next_ticket += 1;
        self.actions.push(Action::Send { line, ticket });
        ticket
    }

    pub(crate) fn send_command(&mut self, command: &str, params: &[&str]) {
        match build(command, params) {
            Some(line) => {
                self.send_line(line);
            }
            None => debug!(command, "refused to send a malformed command"),
        }
    }

    /// Handles CTCP other than ACTION. A question is a `PRIVMSG` and an answer
    /// is a `NOTICE`, which is the rule that keeps two clients from trading one
    /// line forever: what this sends can never be read back as a question, and
    /// what arrives on a `NOTICE` is somebody's answer and is only drawn. #572
    pub(super) fn handle_incoming_ctcp(
        &mut self,
        sender: &Sender,
        command: &str,
        request: &str,
        args: &str,
    ) -> (MessageKind, String) {
        let args = args.trim();
        let asked = !sender.is_self && !command.eq_ignore_ascii_case("NOTICE");

        if request.eq_ignore_ascii_case("VERSION") {
            if args.is_empty() {
                if asked {
                    self.reply_ctcp(&sender.nick, &client::ctcp_version_body());
                }
                return (
                    MessageKind::Server,
                    format!("{} asked for CTCP VERSION", sender.nick),
                );
            }
            return (
                MessageKind::Server,
                format!("{} CTCP VERSION: {args}", sender.nick),
            );
        }

        if request.eq_ignore_ascii_case("PING") {
            if asked {
                self.reply_ctcp(&sender.nick, &text::ctcp_wrap("PING", args));
            }
            let text = if args.is_empty() {
                format!("{} CTCP PING", sender.nick)
            } else {
                format!("{} CTCP PING: {args}", sender.nick)
            };
            return (MessageKind::Server, text);
        }

        (
            MessageKind::Server,
            format!("{} asked for CTCP {request}", sender.nick),
        )
    }

    /// CTCP replies travel on a `NOTICE`, always, so that nothing this client
    /// sends can draw an answer out of the client it is sent to.
    pub(super) fn reply_ctcp(&mut self, nick: &str, body: &str) {
        match MessageBuilder::new("NOTICE")
            .param(nick)
            .param(body)
            .build()
        {
            Ok(message) => {
                self.send_line(message.to_line());
            }
            Err(error) => {
                debug!(%nick, %body, %error, "refused to send a CTCP reply");
            }
        }
    }

    pub(crate) fn track_pending(
        &mut self,
        ticket: u64,
        label: Option<String>,
        message: ChatMessage,
    ) {
        self.pending.push(PendingSend {
            ticket,
            label,
            message,
        });
        // A server that negotiated `echo-message` and then does not echo would
        // grow this list forever. Only a written line can be abandoned that
        // way: one still waiting for the socket has a state change coming, and
        // dropping it is how a paste longer than the cap would strand its
        // oldest lines at `Pending`.
        if self.pending.len() > 64 {
            let written = self.written;
            if let Some(index) = self
                .pending
                .iter()
                .position(|pending| pending.ticket <= written)
            {
                self.pending.remove(index);
            }
        }
    }

    /// Remembers that a typing notification went out under this label. Keeps a
    /// few: see the field.
    pub(crate) fn sent_typing_as(&mut self, label: String) {
        self.typing_labels.push_back(label);
        while self.typing_labels.len() > 8 {
            self.typing_labels.pop_front();
        }
    }

    /// Whether this label named a typing notification, forgetting it if it did:
    /// one answer is all there is to match.
    pub(super) fn was_typing_notification(&mut self, label: &str) -> bool {
        let Some(at) = self.typing_labels.iter().position(|sent| sent == label) else {
            return false;
        };
        self.typing_labels.remove(at);
        true
    }

    pub(crate) fn next_label(&mut self) -> String {
        let label = format!("ircx-{}", self.next_label);
        self.next_label += 1;
        label
    }
}
