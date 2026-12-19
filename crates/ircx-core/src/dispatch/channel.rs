//! Slash commands about a channel and the people in it: join, part, topic, modes, kicks, bans, invites, LIST.

use super::*;

impl SessionState {
    /// Closes a conversation and forgets it, so a restart does not reopen it.
    ///
    /// The window has had this since #121, by right-clicking the sidebar row;
    /// #158 is that the typed form was offered by the palette and did not
    /// exist. Naming one is for closing a conversation you are not looking at.
    pub(super) fn cmd_close_here(&mut self, target: &str, args: &str) -> CommandOutcome {
        let named = args.split_whitespace().next().unwrap_or(target);
        if named == SERVER_TARGET {
            return CommandOutcome::Rejected(
                "This tab is the server's, and closing it would leave the network with nowhere to speak.".into(),
            );
        }
        let key = self.fold(named);
        if !self.channels.contains_key(&key) && !self.queries.contains_key(&key) {
            return CommandOutcome::Rejected(format!(
                "`{named}` is not a conversation that is open"
            ));
        }
        self.cmd_close(named);
        CommandOutcome::Handled
    }

    pub(super) fn cmd_join(&mut self, args: &str) -> CommandOutcome {
        let mut parts = args.split_whitespace();
        let Some(channel) = parts.next() else {
            return CommandOutcome::Rejected("`/join #channel [key]` needs a channel".into());
        };
        let channel = self.qualify_channel(channel);
        self.send_join(&channel, parts.next());
        CommandOutcome::Handled
    }

    pub(super) fn cmd_part(&mut self, target: &str, args: &str) -> CommandOutcome {
        let (channel, reason) = match args.split_once(' ') {
            Some((first, rest)) if self.isupport.is_channel(first) => (first.to_string(), rest),
            _ if self.isupport.is_channel(args) => (args.to_string(), ""),
            _ => (target.to_string(), args),
        };
        if !self.isupport.is_channel(&channel) {
            return CommandOutcome::Rejected("`/part` only works in a channel".into());
        }
        self.send_part(&channel, (!reason.is_empty()).then_some(reason));
        CommandOutcome::Handled
    }

    /// `+o`, `-o`, `+v`, `-v` for each name given.
    ///
    /// One `MODE` per name rather than the several a server would take at
    /// once. How many that is is `MODES` in `ISUPPORT`, which this client does
    /// not read, and the number below it is three — so a line packing four
    /// would be refused on the servers that say the least about themselves.
    /// Two lines that work beat one that might not.
    pub(super) fn cmd_status(
        &mut self,
        target: &str,
        args: &str,
        mode: &str,
        usage: &str,
    ) -> CommandOutcome {
        if !self.isupport.is_channel(target) {
            return CommandOutcome::Rejected(format!("`{usage}` only works in a channel"));
        }
        let nicks: Vec<&str> = args.split_whitespace().collect();
        if nicks.is_empty() {
            return CommandOutcome::Rejected(format!("`{usage}` needs a name"));
        }
        for nick in nicks {
            self.send_command("MODE", &[target, mode, nick]);
        }
        CommandOutcome::Handled
    }

    /// Bans, lifts them, and with no argument asks who is banned.
    ///
    /// The bare form is the question `/ignore` answers the same way, and the
    /// server answers it: `MODE #channel +b` with nothing after it is how the
    /// list is asked for, and the reply already draws.
    pub(super) fn cmd_ban(&mut self, target: &str, args: &str, adding: bool) -> CommandOutcome {
        let usage = match adding {
            true => "/ban [nick|mask]...",
            false => "/unban <mask>...",
        };
        if !self.isupport.is_channel(target) {
            return CommandOutcome::Rejected(format!("`{usage}` only works in a channel"));
        }
        let masks: Vec<String> = args.split_whitespace().map(ban_mask).collect();
        if masks.is_empty() {
            if !adding {
                return CommandOutcome::Rejected(format!("`{usage}` needs a mask"));
            }
            self.send_command("MODE", &[target, "+b"]);
            return CommandOutcome::Handled;
        }
        let mode = match adding {
            true => "+b",
            false => "-b",
        };
        for mask in masks {
            self.send_command("MODE", &[target, mode, &mask]);
        }
        CommandOutcome::Handled
    }

    /// The ban goes first, so the door is shut before they are put through it.
    /// The other order is a race the kicked party can win.
    pub(super) fn cmd_kickban(&mut self, target: &str, args: &str) -> CommandOutcome {
        if !self.isupport.is_channel(target) {
            return CommandOutcome::Rejected("`/kickban` only works in a channel".into());
        }
        let (nick, reason) = args.split_once(' ').unwrap_or((args, ""));
        if nick.is_empty() {
            return CommandOutcome::Rejected("`/kickban <nick> [reason]` needs a name".into());
        }
        self.send_command("MODE", &[target, "+b", &ban_mask(nick)]);
        match reason.trim().is_empty() {
            true => self.send_command("KICK", &[target, nick]),
            false => self.send_command("KICK", &[target, nick, reason.trim()]),
        }
        CommandOutcome::Handled
    }

    /// Asks who is in a channel and draws the answer.
    ///
    /// The member list beside the conversation is the same fact continuously,
    /// so this is not how anybody finds out who is here. What it is for is the
    /// two lists disagreeing: this asks the server again and writes down what
    /// it said, which is the only way to see that they have.
    pub(super) fn cmd_names(&mut self, target: &str, args: &str) -> CommandOutcome {
        let channel = match self.isupport.is_channel(args) {
            true => args.to_string(),
            false => target.to_string(),
        };
        if !self.isupport.is_channel(&channel) {
            return CommandOutcome::Rejected("`/names [#channel]` only works in a channel".into());
        }
        self.named.insert(self.fold(&channel));
        self.send_command("NAMES", &[&channel]);
        CommandOutcome::Handled
    }

    /// Leaves and rejoins, which is what clears a mode somebody set on you.
    ///
    /// No key is sent, the same as the rejoin after a reconnect: this client
    /// does not keep the one a channel was joined with, so a `+k` channel is
    /// left rather than cycled. That is a gap in both paths and is not this
    /// command's to close.
    pub(super) fn cmd_cycle(&mut self, target: &str, args: &str) -> CommandOutcome {
        let channel = match self.isupport.is_channel(args) {
            true => args.to_string(),
            false => target.to_string(),
        };
        if !self.isupport.is_channel(&channel) {
            return CommandOutcome::Rejected("`/cycle [#channel]` only works in a channel".into());
        }
        // Read before the part, and handed back to the join: without it a
        // `+k` channel is left rather than cycled, which is the whole of what
        // this command must not do.
        let key = self.channel_key(&channel);
        self.send_part(&channel, None);
        self.send_join(&channel, key.as_deref());
        CommandOutcome::Handled
    }

    /// Asks to be let into a channel. Named explicitly, because knocking is
    /// what you do at one you are not in.
    pub(super) fn cmd_knock(&mut self, args: &str) -> CommandOutcome {
        let (channel, reason) = args.split_once(' ').unwrap_or((args, ""));
        if !self.isupport.is_channel(channel) {
            return CommandOutcome::Rejected("`/knock <#channel> [text]` needs a channel".into());
        }
        match reason.trim().is_empty() {
            true => self.send_command("KNOCK", &[channel]),
            false => self.send_command("KNOCK", &[channel, reason.trim()]),
        }
        CommandOutcome::Handled
    }

    pub(super) fn cmd_topic(&mut self, target: &str, args: &str) -> CommandOutcome {
        if !self.isupport.is_channel(target) {
            return CommandOutcome::Rejected("`/topic` only works in a channel".into());
        }
        match args.is_empty() {
            true => self.send_command("TOPIC", &[target]),
            false => self.send_command("TOPIC", &[target, args]),
        }
        CommandOutcome::Handled
    }

    pub(super) fn cmd_mode(&mut self, target: &str, args: &str) -> CommandOutcome {
        let mut params: Vec<&str> = args.split_whitespace().collect();
        let first_is_target = params
            .first()
            .is_some_and(|first| self.isupport.is_channel(first) || self.is_me(first));
        if !first_is_target {
            params.insert(0, target);
        }
        if params.len() == 1 && !self.isupport.is_channel(params[0]) {
            return CommandOutcome::Rejected("`/mode [target] <modes>` needs modes".into());
        }
        self.send_command("MODE", &params);
        CommandOutcome::Handled
    }

    pub(super) fn cmd_kick(&mut self, target: &str, args: &str) -> CommandOutcome {
        if !self.isupport.is_channel(target) {
            return CommandOutcome::Rejected("`/kick` only works in a channel".into());
        }
        let (nick, reason) = args.split_once(' ').unwrap_or((args, ""));
        if nick.is_empty() {
            return CommandOutcome::Rejected("`/kick <nickname> [reason]` needs a name".into());
        }
        match reason.is_empty() {
            true => self.send_command("KICK", &[target, nick]),
            false => self.send_command("KICK", &[target, nick, reason]),
        }
        CommandOutcome::Handled
    }

    /// The channel is the tab it was typed in unless a second word names one,
    /// which is how the header's invite control spells it.
    pub(super) fn cmd_invite(&mut self, target: &str, args: &str) -> CommandOutcome {
        let mut parts = args.split_whitespace();
        let Some(nick) = parts.next() else {
            return CommandOutcome::Rejected("`/invite <nickname> [#channel]` needs a name".into());
        };
        let channel = parts.next().unwrap_or(target);
        if !self.isupport.is_channel(channel) {
            return CommandOutcome::Rejected(
                "`/invite` needs a channel: name one, or run it in the channel's tab".into(),
            );
        }
        self.send_command("INVITE", &[nick, channel]);
        CommandOutcome::Handled
    }

    /// A pattern is worth passing on: it is the difference between the handful
    /// of channels somebody is looking for and the twenty thousand a network
    /// has. What comes back is collected rather than printed — see #125.
    pub(super) fn cmd_list(&mut self, args: &str) -> CommandOutcome {
        match args.is_empty() {
            true => self.send_command("LIST", &[]),
            false => self.send_command("LIST", &[args]),
        }
        CommandOutcome::Handled
    }
}
