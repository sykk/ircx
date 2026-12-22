//! Slash commands about this client and its account: /setname, /verify, /oper, away, ignore and MONITOR.

use super::*;

impl SessionState {
    /// Refused rather than sent where the capability is off.
    pub(super) fn cmd_setname(&mut self, args: &str) -> CommandOutcome {
        if args.is_empty() {
            return CommandOutcome::Rejected("`/setname <text>` needs a name".into());
        }
        if !self.caps.is_enabled("setname") {
            return CommandOutcome::Rejected(format!(
                "{} does not offer setname. Change the real name in this network's settings and reconnect.",
                self.network_name()
            ));
        }
        self.send_command("SETNAME", &[args]);
        CommandOutcome::Handled
    }

    /// Finishes a registration the server sent a code out for.
    pub(super) fn cmd_verify(&mut self, args: &str) -> CommandOutcome {
        if !self.caps.is_enabled(REGISTRATION) {
            return CommandOutcome::Rejected(format!(
                "{} does not verify accounts from the client. Follow what it sent you instead.",
                self.network_name()
            ));
        }
        let (account, code) = match args.split_once(char::is_whitespace) {
            Some((account, code)) => (account.to_string(), code.trim()),
            None => (self.nick.clone(), args),
        };
        if code.is_empty() {
            return CommandOutcome::Rejected("`/verify [account] <code>` needs a code".into());
        }
        self.send_command("VERIFY", &[&account, code]);
        CommandOutcome::Handled
    }

    /// Takes server operator.
    pub(super) fn cmd_oper(&mut self, args: &str) -> CommandOutcome {
        let Some((name, password)) = args.split_once(' ') else {
            return CommandOutcome::Rejected("`/oper <name> <password>` needs both".into());
        };
        let password = password.trim();
        if name.is_empty() || password.is_empty() {
            return CommandOutcome::Rejected("`/oper <name> <password>` needs both".into());
        }
        self.send_command("OPER", &[name, password]);
        CommandOutcome::Handled
    }

    /// `/away` marks you away and `/back` is the only thing that clears it.
    pub(super) fn cmd_away(&mut self, args: &str) -> CommandOutcome {
        let reason = match args.is_empty() {
            false => args.to_string(),
            true => self
                .config
                .away_message
                .clone()
                .unwrap_or_else(|| DEFAULT_AWAY.to_string()),
        };
        self.send_command("AWAY", &[&reason]);
        self.set_away_source(Some(AwaySource::Reader));
        CommandOutcome::Handled
    }

    pub(super) fn cmd_back(&mut self) -> CommandOutcome {
        self.send_command("AWAY", &[]);
        self.set_away_source(None);
        CommandOutcome::Handled
    }

    /// Stops hearing from somebody, or says who is already ignored.
    pub(super) fn cmd_ignore(&mut self, target: &str, args: &str) -> CommandOutcome {
        let Some(nick) = args.split_whitespace().next() else {
            let mut nicks = self.ignored.clone();
            nicks.sort_by_key(|nick| nick.to_lowercase());
            let text = match nicks.is_empty() {
                true => "Nobody is ignored on this network.".to_string(),
                false => format!("Ignored on this network: {}", nicks.join(", ")),
            };
            self.note(SERVER_TARGET, MessageKind::Client, text);
            return CommandOutcome::Handled;
        };
        if self.fold(nick) == self.fold(&self.nick) {
            return CommandOutcome::Rejected("You cannot ignore yourself.".into());
        }
        if self.is_ignored(nick) {
            return CommandOutcome::Rejected(format!("{nick} is already ignored."));
        }
        self.ignore(nick, true);
        self.note(
            target,
            MessageKind::Client,
            format!("Ignoring {nick}. Nothing they say from now on is kept."),
        );
        CommandOutcome::Handled
    }

    /// Hears from somebody again.
    pub(super) fn cmd_unignore(&mut self, target: &str, args: &str) -> CommandOutcome {
        let Some(nick) = args.split_whitespace().next() else {
            return CommandOutcome::Rejected("`/unignore <nick>` needs a nickname".into());
        };
        if !self.is_ignored(nick) {
            return CommandOutcome::Rejected(format!("{nick} is not ignored."));
        }
        self.ignore(nick, false);
        // In the conversation, unlike the list: this one answers something the
        // reader just typed there, and there is one of it.
        self.note(
            target,
            MessageKind::Client,
            format!("No longer ignoring {nick}. What they said meanwhile was not kept."),
        );
        CommandOutcome::Handled
    }

    pub(super) fn cmd_watch(&mut self, target: &str, args: &str) -> CommandOutcome {
        let Some(argument) = args.split_whitespace().next() else {
            let mut nicks = self.watched.clone();
            nicks.sort_by_key(|nick| nick.to_lowercase());
            let text = match nicks.is_empty() {
                true => "Nobody is watched on this network.".to_string(),
                false => format!("Watched on this network: {}", nicks.join(", ")),
            };
            self.note(SERVER_TARGET, MessageKind::Client, text);
            return CommandOutcome::Handled;
        };
        let (nick, watched) = match argument.strip_prefix('-') {
            Some("") => {
                return CommandOutcome::Rejected(
                    "`/watch -<nick>` needs a nickname after the hyphen".into(),
                );
            }
            Some(nick) => (nick, false),
            None => (argument, true),
        };
        if self.fold(nick) == self.fold(&self.nick) {
            return CommandOutcome::Rejected("You cannot watch yourself.".into());
        }
        if self.is_watched(nick) == watched {
            return CommandOutcome::Rejected(match watched {
                true => format!("{nick} is already watched."),
                false => format!("{nick} is not watched."),
            });
        }
        self.watch(nick, watched);
        self.note(
            target,
            MessageKind::Client,
            match watched {
                true => format!("Watching {nick}."),
                false => format!("No longer watching {nick}."),
            },
        );
        CommandOutcome::Handled
    }
}
