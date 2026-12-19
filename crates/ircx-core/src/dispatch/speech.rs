//! Slash commands that say something or name someone: /msg, CTCP, reactions, /me, /query, /redact, /raw, /help.

use super::*;

impl SessionState {
    /// The list goes into the tab it was asked for, as client notes, so it
    /// lands where the user is looking and scrolls like everything else there.
    pub(super) fn cmd_help(&mut self, target: &str) -> CommandOutcome {
        self.note_block(target, HELP);
        CommandOutcome::Handled
    }

    pub(super) fn cmd_msg(&mut self, args: &str, kind: MessageKind) -> CommandOutcome {
        let Some((target, text)) = args.split_once(' ') else {
            return CommandOutcome::Rejected("`/msg <target> <message>` needs both".into());
        };
        if text.trim().is_empty() {
            return CommandOutcome::Rejected("`/msg <target> <message>` needs both".into());
        }
        if !self.isupport.is_channel(target) {
            self.touch_query(target, None);
        }
        for message in self.say(target, text, kind, None) {
            self.append(message);
        }
        CommandOutcome::Handled
    }

    /// `/ctcp sable version` sends `\x01VERSION\x01` in a private message. In a
    /// query tab, `/ctcp version` uses the person being spoken with.
    pub(super) fn cmd_ctcp(&mut self, target: &str, args: &str) -> CommandOutcome {
        let args = args.trim();
        if args.is_empty() {
            return CommandOutcome::Rejected(
                "`/ctcp <nick> <command> [args]` needs a nick and a command".into(),
            );
        }

        let (nick, command, parameter) = {
            let mut words = args.splitn(3, ' ');
            let first = words.next().unwrap_or("").trim();
            let second = words.next();
            let third = words.next().unwrap_or("").trim();

            match second {
                Some(command) => (
                    first.to_string(),
                    command.trim().to_string(),
                    third.to_string(),
                ),
                None if target != SERVER_TARGET && !self.isupport.is_channel(target) => {
                    (target.to_string(), first.to_string(), String::new())
                }
                None => {
                    return CommandOutcome::Rejected(
                        "`/ctcp <nick> <command> [args]` needs a nick and a command".into(),
                    );
                }
            }
        };

        if nick.is_empty() || command.is_empty() {
            return CommandOutcome::Rejected(
                "`/ctcp <nick> <command> [args]` needs a nick and a command".into(),
            );
        }
        if command.contains('\0') || parameter.contains('\0') {
            return CommandOutcome::Rejected("CTCP cannot carry a null byte".into());
        }

        if !self.isupport.is_channel(&nick) {
            self.touch_query(&nick, None);
        }

        let body = text::ctcp_wrap(&command.to_ascii_uppercase(), parameter.trim());
        match MessageBuilder::new("PRIVMSG")
            .param(&nick)
            .param(body)
            .build()
        {
            Ok(message) => {
                self.send_line(message.to_line());
            }
            Err(_) => {
                return CommandOutcome::Rejected(format!(
                    "`{nick}` is not a target ircx can send to"
                ));
            }
        }
        CommandOutcome::Handled
    }

    /// The timeline sends every reaction through here, spelling the msgid it
    /// already holds, so a click and a typed line take one path. The value is
    /// the rest of the line rather than one word: the `react` tag puts no
    /// restriction on it, and `hear hear` is a reaction.
    pub(super) fn cmd_react(&mut self, target: &str, args: &str, active: bool) -> CommandOutcome {
        let verb = if active { "react" } else { "unreact" };
        let usage = format!("`/{verb} <msgid> <value>` needs both");

        let Some((message, value)) = args.split_once(' ') else {
            return CommandOutcome::Rejected(usage);
        };
        let value = value.trim();
        if message.is_empty() || value.is_empty() {
            return CommandOutcome::Rejected(usage);
        }
        if target == SERVER_TARGET {
            return CommandOutcome::Rejected(
                "This tab is the server's, not a conversation. A reaction is addressed to the channel or person the message was in.".into(),
            );
        }
        if !self.caps.is_enabled("message-tags") {
            return CommandOutcome::Rejected(format!(
                "{} does not offer message-tags, so reactions cannot be sent here.",
                self.network_name()
            ));
        }

        self.send_react(target, message, value, active);
        CommandOutcome::Handled
    }

    pub(super) fn cmd_me(
        &mut self,
        target: &str,
        args: &str,
        reply_to: Option<&str>,
    ) -> CommandOutcome {
        if args.is_empty() {
            return CommandOutcome::Rejected("`/me <action>` needs something to do".into());
        }
        self.say_here(target, args, MessageKind::Action, reply_to)
    }

    pub(super) fn cmd_query(&mut self, args: &str) -> CommandOutcome {
        let (nick, text) = args.split_once(' ').unwrap_or((args, ""));
        if nick.is_empty() {
            return CommandOutcome::Rejected("`/query <nickname>` needs a nickname".into());
        }
        self.touch_query(nick, None);
        if !text.trim().is_empty() {
            for message in self.say(nick, text, MessageKind::Privmsg, None) {
                self.append(message);
            }
        }
        CommandOutcome::Handled
    }

    /// Withdraws a message.
    ///
    /// Whether it may be withdrawn is the server's answer and not this
    /// client's: an operator may take away somebody else's line, a window may
    /// have closed on your own, and both come back as a `FAIL REDACT` that
    /// already draws. So nothing here checks who sent what — sending the line
    /// and reading the refusal is the only account of the rules that is not a
    /// guess about them.
    pub(super) fn cmd_redact(&mut self, target: &str, args: &str) -> CommandOutcome {
        let (msgid, reason) = args.split_once(' ').unwrap_or((args, ""));
        if msgid.is_empty() {
            return CommandOutcome::Rejected("`/redact <msgid> [reason]` needs a message".into());
        }
        if target == SERVER_TARGET {
            return CommandOutcome::Rejected(
                "This tab is the server's, not a conversation. A redaction is addressed to the channel or person the message was in.".into(),
            );
        }
        if !self.caps.is_enabled(REDACTION) {
            return CommandOutcome::Rejected(format!(
                "{} does not offer message redaction, so a message cannot be withdrawn here.",
                self.network_name()
            ));
        }
        let reason = reason.trim();
        match reason.is_empty() {
            true => self.send_command("REDACT", &[target, msgid]),
            false => self.send_command("REDACT", &[target, msgid, reason]),
        }
        CommandOutcome::Handled
    }

    pub(super) fn cmd_raw(&mut self, args: &str) -> CommandOutcome {
        if args.is_empty() {
            return CommandOutcome::Rejected("`/raw <line>` needs a line".into());
        }
        if args.len() + 2 > MAX_MESSAGE_BYTES {
            return CommandOutcome::Rejected(format!(
                "That line is {} bytes; the protocol allows {}.",
                args.len() + 2,
                MAX_MESSAGE_BYTES
            ));
        }
        self.send_line(args.to_string());
        CommandOutcome::Handled
    }
}
