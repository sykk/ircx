use ircx_ipc::{ChatMessage, CommandOutcome, Delivery, MessageKind, Query, SaslMechanism};
use ircx_proto::{MessageBuilder, MAX_MESSAGE_BYTES};
use uuid::Uuid;

use crate::multiline;
use crate::session::{build, Action, AwaySource, SaslCredentials, SessionState, SERVER_TARGET};
use crate::text;

mod account;
mod channel;
mod speech;

/// What a bare `/away` says on a network that has no default of its own.
///
/// A reason is not optional the way `PART`'s and `QUIT`'s are: `AWAY` with an
/// empty trailing parameter is how several servers read "back", so there is
/// nothing to send that means away and says nothing.
pub(crate) const DEFAULT_AWAY: &str = "Away";

/// What `/help` prints. It lists `/connect` and `/disconnect` although this
/// table answers to neither: they act on the connection rather than travelling
/// over it, so the window performs them, and a reader asking what ircx knows
/// does not care which layer answers.
const HELP: &str = "\
/join #channel [key]      join a channel
/part [#channel] [reason] leave it
/msg <target> <text>      send without opening a tab
/query <nick> [text]      open a tab for one person
/me <action>              speak in the third person
/notice <target> <text>   send a notice
/ctcp <nick> <cmd> [args] send a CTCP query
/react <msgid> <value>    react to a message
/unreact <msgid> <value>  take that reaction back
/redact <msgid> [reason]  withdraw a message you sent
/nick <nick>              change your nickname
/setname <text>           change the real name a whois shows
/topic [text]             read or set the topic
/mode [target] <modes>    read or set modes
/kick <nick> [reason]     remove someone from the channel
/kickban <nick> [reason]  ban the nick and remove them
/op <nick>...             give channel operator
/deop <nick>...           take it away
/voice <nick>...          give voice
/devoice <nick>...        take it away
/ban [nick|mask]...       ban, or read the list with no argument
/unban <mask>...          lift a ban
/names [#channel]         who is in it, as the server has it
/cycle [#channel]         leave and come straight back
/knock <#channel> [text]  ask to be let into an invite-only channel
/oper <name> <password>   take server operator
/list [pattern]           find channels, filtered by the server
/invite <nick> [#channel] invite someone in
/whois <nick>             look someone up
/whowas <nick>            look up somebody who has gone
/verify [account] <code>  finish registering an account
/away [reason]            mark yourself away
/back                     come back
/ignore [nick]            stop hearing from somebody, or list who is ignored
/unignore <nick>          hear from them again
/watch [nick|-nick]       follow a nickname, remove with -nick, or list
/quit [reason]            disconnect
/raw <line>               send a line to the server untouched
/close [target]           close a conversation and forget it
/connect                  connect this network
/disconnect [reason]      disconnect it, leaving its conversations open
/help                     this list";

impl SessionState {
    /// Composer input: a slash command, or text to say in `target`.
    ///
    /// `reply_to` is the server `msgid` of the message being answered, which
    /// only the arms that say something use. `/msg` and `/query` address
    /// somebody else, so a parent staged in this conversation does not follow
    /// them there.
    pub fn submit(
        &mut self,
        target: &str,
        input: &str,
        reply_to: Option<&str>,
    ) -> (CommandOutcome, Vec<Action>) {
        let outcome = self.dispatch(target, input, reply_to);
        (outcome, self.drain())
    }

    pub fn join(&mut self, channel: &str, key: Option<&str>) -> Vec<Action> {
        self.send_join(channel, key);
        self.drain()
    }

    pub fn part(&mut self, channel: &str, reason: Option<&str>) -> Vec<Action> {
        self.send_part(channel, reason);
        self.drain()
    }

    pub fn open_query(&mut self, nick: &str) -> (Query, Vec<Action>) {
        self.touch_query(nick, None);
        let key = self.fold(nick);
        (self.query(&key), self.drain())
    }

    /// Keeps the key for reconnect and `/cycle`. The keyring is updated only
    /// when the server confirms the join; a rejected key must not replace the
    /// last one that worked.
    pub(crate) fn send_join(&mut self, channel: &str, key: Option<&str>) {
        let folded = self.fold(channel);
        match key {
            Some(key) => self.channel_keys.insert(folded.clone(), key.to_string()),
            None => self.channel_keys.remove(&folded),
        };
        match key {
            Some(key) => self.send_command("JOIN", &[channel, key]),
            None => self.send_command("JOIN", &[channel]),
        }
    }

    /// The key this session last joined a channel with, if it has one.
    fn channel_key(&self, channel: &str) -> Option<String> {
        self.channel_keys.get(&self.fold(channel)).cloned()
    }

    /// The network's own default stands in for a reason nobody typed, and no
    /// reason at all is what is sent when it has none either. `PART` and `QUIT`
    /// are both allowed to carry nothing, and a client that supplies its own
    /// name there — which this one did — signs everybody off with an
    /// advertisement they did not write.
    fn send_part(&mut self, channel: &str, reason: Option<&str>) {
        let default = self.config.part_message.clone();
        match reason.or(default.as_deref()) {
            Some(reason) => self.send_command("PART", &[channel, reason]),
            None => self.send_command("PART", &[channel]),
        }
    }

    fn send_quit(&mut self, reason: Option<&str>) {
        let default = self.config.quit_message.clone();
        match reason.or(default.as_deref()) {
            Some(reason) => self.send_command("QUIT", &[reason]),
            None => self.send_command("QUIT", &[]),
        }
        self.actions.push(Action::Close);
    }

    /// Leaves the channel if we are still in it and drops what we held for it,
    /// including its place in the set of conversations a restart reopens.
    pub fn close_target(&mut self, target: &str) -> Vec<Action> {
        self.cmd_close(target);
        self.drain()
    }

    fn cmd_close(&mut self, target: &str) {
        let key = self.fold(target);
        self.read_markers.remove(&key);
        self.unread_at.remove(&key);
        if let Some(channel) = self.channels.remove(&key) {
            if channel.joined {
                // Through `send_part`, because leaving is leaving: the channel
                // sees the same line whether the reader typed `/part` or closed
                // the conversation.
                self.send_part(&channel.name, None);
            }
            self.actions.push(Action::Forget(channel.name.clone()));
            self.emit(ircx_ipc::IrcxEvent::ChannelRemoved {
                network: self.network_id().clone(),
                name: channel.name,
            });
        }
        if let Some(query) = self.queries.remove(&key) {
            self.unmonitor(&key, &query.nick);
            self.actions.push(Action::Forget(query.nick.clone()));
            self.emit(ircx_ipc::IrcxEvent::QueryRemoved {
                network: self.network_id().clone(),
                nick: query.nick,
            });
            self.sync_monitor();
        }
    }

    pub fn raw(&mut self, line: &str) -> Vec<Action> {
        self.cmd_raw(line);
        self.drain()
    }

    /// Registers an account with the network: by the capability where there is
    /// one, and by NickServ where there is not.
    ///
    /// `draft/account-registration` is the same act the guided Libera flow was
    /// already performing by hand. What it changes is who knows the rules — the
    /// server says whether it takes registrations at all, whether an account may
    /// be named anything but the current nick, and whether it wants an email,
    /// instead of this client holding one network's answers to those. Where the
    /// capability is absent the message to NickServ is still what works, which
    /// is the ordinary bargain: a missing capability reduces what is offered
    /// rather than failing.
    ///
    /// Either way the SASL PLAIN login is saved, because registering an account
    /// this client then cannot sign in with is half a job.
    pub fn register_account(
        &mut self,
        account: &str,
        password: &str,
        email: &str,
    ) -> Result<Vec<Action>, String> {
        if password.is_empty() {
            return Err(format!(
                "Enter a password for the {} account",
                self.network_name()
            ));
        }
        if !self.registered {
            return Err(format!(
                "{} is not ready yet — wait until it is connected",
                self.network_name()
            ));
        }

        if self.caps.is_enabled(REGISTRATION) {
            let offered = self.caps.value(REGISTRATION);
            if !offers(offered, "custom-account-name") && !self.is_me(account) {
                return Err(self.must_be_the_nick());
            }
            if offers(offered, "email-required") && email.is_empty() {
                return Err(format!(
                    "{} needs an email address to register an account",
                    self.network_name()
                ));
            }
            self.remember_registration(account, password, email);
            // `*` is the spelling for an email the server did not ask for.
            let address = match email.is_empty() {
                true => "*",
                false => email,
            };
            self.send_command("REGISTER", &[account, address, password]);
            return Ok(self.drain());
        }

        // No capability, so the account service is the only way in. Atheme's
        // syntax, which is what Libera and the networks like it answer; a
        // server running something else says so in its own words and the reply
        // is drawn like any other.
        if email.is_empty() {
            return Err(format!(
                "Enter an email address for the {} account",
                self.network_name()
            ));
        }
        if !self.is_me(account) {
            return Err(self.must_be_the_nick());
        }
        self.remember_registration(account, password, email);
        self.send_command(
            "PRIVMSG",
            &["NickServ", &format!("REGISTER {password} {email}")],
        );
        Ok(self.drain())
    }

    fn must_be_the_nick(&self) -> String {
        format!(
            "{} registers the nick currently in use ({}). Enter that nick or change it first.",
            self.network_name(),
            self.nick
        )
    }

    /// Saves the login the registration is for, and holds the two values a
    /// reply may echo so the raw log does not carry them.
    fn remember_registration(&mut self, account: &str, password: &str, email: &str) {
        self.config.sasl = Some(SaslCredentials {
            mechanism: SaslMechanism::Plain,
            account: account.to_string(),
            password: Some(password.to_string()),
        });
        self.registration_secrets = Some((password.to_string(), email.to_string()));
    }

    pub fn quit(&mut self, reason: Option<&str>) -> Vec<Action> {
        self.send_quit(reason);
        self.drain()
    }

    /// Silent without `message-tags`: typing is a courtesy, not an error.
    ///
    /// Labelled where the server will carry one, and the label is the whole of
    /// #591: a channel that refuses the notification answers with a `404`, and
    /// an answer that cannot be told from the answer to a message was described
    /// to the reader as their message having been refused — twice a line,
    /// before they had sent one. What this client labels, it can recognise.
    ///
    /// The cost is an `ACK` where the server has `labeled-response` and not
    /// `echo-message`, which is the only answer a notification draws when it is
    /// taken. Nothing is drawn for one, and it is the price of not lying about
    /// the refusal.
    pub fn set_typing(&mut self, target: &str, active: bool) -> Vec<Action> {
        if self.caps.is_enabled("message-tags") {
            let state = if active { "active" } else { "done" };
            let label = self
                .caps
                .is_enabled("labeled-response")
                .then(|| self.next_label());
            let mut builder = MessageBuilder::new("TAGMSG")
                .tag("+typing", Some(state.into()))
                .param(target);
            if let Some(label) = label.clone() {
                builder = builder.tag("label", Some(label));
            }
            if let Ok(message) = builder.build() {
                self.send_line(message.to_line());
                if let Some(label) = label {
                    self.sent_typing_as(label);
                }
            }
        }
        self.drain()
    }

    /// Reacts to `message`, or takes that reaction back. `message` is a server
    /// `msgid`; a locally minted id names nothing anyone else can resolve.
    ///
    /// Silent without `message-tags`, like typing above it. The sender's own
    /// copy is emitted here rather than waited for: only `echo-message` would
    /// bring one back, and a reaction everyone sees except the person who sent
    /// it is worse than none.
    pub fn react(&mut self, target: &str, message: &str, emoji: &str, active: bool) -> Vec<Action> {
        if self.caps.is_enabled("message-tags") {
            self.send_react(target, message, emoji, active);
        }
        self.drain()
    }

    /// The capability check belongs to the callers: `react` above is silent
    /// without `message-tags` because nothing asked for it, while `/react`
    /// below says why, because someone typed it.
    fn send_react(&mut self, target: &str, message: &str, emoji: &str, active: bool) {
        if message.is_empty() || emoji.is_empty() {
            return;
        }
        let tag = match active {
            true => "+draft/react",
            false => "+draft/unreact",
        };
        if let Ok(line) = MessageBuilder::new("TAGMSG")
            .tag("+reply", Some(message.to_string()))
            .tag(tag, Some(emoji.to_string()))
            .param(target)
            .build()
        {
            self.send_line(line.to_line());
            self.emit(ircx_ipc::IrcxEvent::ReactionChanged {
                network: self.network_id().clone(),
                target: target.to_string(),
                message: message.to_string(),
                nick: self.nick.clone(),
                emoji: emoji.to_string(),
                active,
            });
        }
    }

    pub(crate) fn dispatch(
        &mut self,
        target: &str,
        input: &str,
        reply_to: Option<&str>,
    ) -> CommandOutcome {
        if !self.registered && (!input.starts_with('/') || input.starts_with("//")) {
            return CommandOutcome::Rejected(format!(
                "Not connected to {} yet",
                self.network_name()
            ));
        }
        let Some(rest) = input.strip_prefix('/') else {
            return self.say_here(target, input, MessageKind::Privmsg, reply_to);
        };
        // `//` is how you start a message with a slash.
        if let Some(text) = rest.strip_prefix('/') {
            return self.say_here(target, &format!("/{text}"), MessageKind::Privmsg, reply_to);
        }

        let (name, args) = rest.split_once(' ').unwrap_or((rest, ""));
        let args = args.trim();
        let name = name.to_ascii_lowercase();
        // Everything else needs a server that has finished registering us.
        if !self.registered && !matches!(name.as_str(), "help" | "raw" | "quote" | "quit") {
            return CommandOutcome::Rejected(format!(
                "Not connected to {} yet",
                self.network_name()
            ));
        }
        match name.as_str() {
            "join" | "j" => self.cmd_join(args),
            "part" | "leave" => self.cmd_part(target, args),
            "msg" => self.cmd_msg(args, MessageKind::Privmsg),
            "notice" => self.cmd_msg(args, MessageKind::Notice),
            "ctcp" => self.cmd_ctcp(target, args),
            "react" => self.cmd_react(target, args, true),
            "unreact" => self.cmd_react(target, args, false),
            "redact" => self.cmd_redact(target, args),
            "me" => self.cmd_me(target, args, reply_to),
            "query" => self.cmd_query(args),
            "nick" => self.one_argument("NICK", args, "/nick <nickname>"),
            "setname" => self.cmd_setname(args),
            "topic" => self.cmd_topic(target, args),
            "mode" => self.cmd_mode(target, args),
            "kick" => self.cmd_kick(target, args),
            "kickban" => self.cmd_kickban(target, args),
            "op" => self.cmd_status(target, args, "+o", "/op <nick>..."),
            "deop" => self.cmd_status(target, args, "-o", "/deop <nick>..."),
            "voice" => self.cmd_status(target, args, "+v", "/voice <nick>..."),
            "devoice" => self.cmd_status(target, args, "-v", "/devoice <nick>..."),
            "ban" => self.cmd_ban(target, args, true),
            "unban" => self.cmd_ban(target, args, false),
            "names" => self.cmd_names(target, args),
            "cycle" => self.cmd_cycle(target, args),
            "knock" => self.cmd_knock(args),
            "oper" => self.cmd_oper(args),
            "invite" => self.cmd_invite(target, args),
            "list" => self.cmd_list(args),
            "whois" => self.one_argument("WHOIS", args, "/whois <nickname>"),
            "whowas" => self.one_argument("WHOWAS", args, "/whowas <nickname>"),
            "verify" => self.cmd_verify(args),
            "away" => self.cmd_away(args),
            "back" => self.cmd_back(),
            "ignore" => self.cmd_ignore(target, args),
            "unignore" => self.cmd_unignore(target, args),
            "watch" => self.cmd_watch(target, args),
            "quit" => {
                self.send_quit((!args.is_empty()).then_some(args));
                CommandOutcome::Handled
            }
            "raw" | "quote" => self.cmd_raw(args),
            "close" => self.cmd_close_here(target, args),
            "help" => self.cmd_help(target),
            other => CommandOutcome::Rejected(format!(
                "`/{other}` is not a command ircx knows. `/help` lists the ones it does."
            )),
        }
    }

    fn one_argument(&mut self, command: &str, args: &str, usage: &str) -> CommandOutcome {
        let argument = args.split_whitespace().next().unwrap_or_default();
        if argument.is_empty() {
            return CommandOutcome::Rejected(format!("`{usage}` needs an argument"));
        }
        self.send_command(command, &[argument]);
        CommandOutcome::Handled
    }

    /// Text typed into a tab. The first piece goes back as the optimistic copy
    /// the caller renders; anything the split produced beyond it is appended
    /// like any other arrival.
    pub(crate) fn say_here(
        &mut self,
        target: &str,
        text: &str,
        kind: MessageKind,
        reply_to: Option<&str>,
    ) -> CommandOutcome {
        if text.trim().is_empty() {
            return CommandOutcome::Handled;
        }
        if target == SERVER_TARGET {
            return CommandOutcome::Rejected(
                "This tab is the server's, not a conversation. Try `/msg <target> <message>`."
                    .into(),
            );
        }
        let mut messages = self.say(target, text, kind, reply_to).into_iter();
        let Some(first) = messages.next() else {
            return CommandOutcome::Rejected(format!(
                "`{target}` is not a target ircx can send to"
            ));
        };
        for message in messages {
            self.append(message);
        }
        CommandOutcome::Sent(Box::new(first))
    }

    /// Splits `text` to fit the wire, sends it, and returns the local copies.
    pub(crate) fn say(
        &mut self,
        target: &str,
        text: &str,
        kind: MessageKind,
        reply_to: Option<&str>,
    ) -> Vec<ChatMessage> {
        // What the user typed names the conversation; the conversation names
        // the message. Typing `/msg nickserv` at an open `NickServ` query would
        // otherwise file the outgoing copy where the replies are not. #190. The
        // line on the wire keeps what was typed: the server does its own
        // folding, and a target it does not know is its answer to give.
        let filed = self.canonical(target);

        let command = match kind {
            MessageKind::Notice => "NOTICE",
            _ => "PRIVMSG",
        };
        let action = kind == MessageKind::Action;
        let budget = self.wire_budget(command, target, action);
        let labels = self.caps.is_enabled("labeled-response");
        // Without `message-tags` the tag cannot travel, and a quote drawn only
        // here names a parent nobody else was shown.
        let parent = reply_to.filter(|_| self.caps.is_enabled("message-tags"));

        if !action && self.caps.is_enabled("batch") && self.caps.is_enabled("draft/multiline") {
            if let Some(limits) = self
                .caps
                .value("draft/multiline")
                .and_then(multiline::limits)
            {
                if let Some((text, components)) = multiline::components(text, budget, limits) {
                    let reference = Uuid::new_v4().simple().to_string();
                    let label = labels.then(|| self.next_label());
                    let mut opening = MessageBuilder::new("BATCH")
                        .param(format!("+{reference}"))
                        .param("draft/multiline")
                        .param(target);
                    if let Some(label) = label.clone() {
                        opening = opening.tag("label", Some(label));
                    }
                    if let Some(parent) = parent {
                        opening = opening.tag("+reply", Some(parent.to_string()));
                    }
                    let Ok(opening) = opening.build() else {
                        return Vec::new();
                    };
                    self.send_line(opening.to_line());

                    for component in components {
                        let mut builder = MessageBuilder::new(command)
                            .tag("batch", Some(reference.clone()))
                            .param(target)
                            .param(component.text);
                        if component.concat {
                            builder = builder.tag("draft/multiline-concat", None);
                        }
                        let Ok(line) = builder.build() else {
                            return Vec::new();
                        };
                        self.send_line(line.to_line());
                    }
                    let Ok(closing) = MessageBuilder::new("BATCH")
                        .param(format!("-{reference}"))
                        .build()
                    else {
                        return Vec::new();
                    };
                    let ticket = self.send_line(closing.to_line());

                    let mut message = self.local_message(&filed, kind, text);
                    message.reply_to = parent.map(str::to_string);
                    message.delivery = Delivery::Pending;
                    self.track_pending(ticket, label, message.clone());
                    return vec![message];
                }
            }
        }

        // A line break cannot travel inside a parameter — it would end the line
        // early and let what follows be read as another command — so each line
        // goes as its own message. `lines` takes the CR of a paste from another
        // window with it; IRC has no empty message, and a NUL cannot be sent.
        let pieces: Vec<String> = text
            .lines()
            .map(|line| line.replace('\0', ""))
            .filter(|line| !line.trim().is_empty())
            .flat_map(|line| text::split_for_wire(&line, budget))
            .collect();

        let mut copies = Vec::new();
        for piece in pieces {
            let body = match action {
                true => format!("\u{1}ACTION {piece}\u{1}"),
                false => piece.clone(),
            };
            let label = labels.then(|| self.next_label());
            let mut builder = MessageBuilder::new(command).param(target).param(body);
            if let Some(label) = label.clone() {
                builder = builder.tag("label", Some(label));
            }
            // Every piece of a split answers the same message. Tagging only the
            // first would leave the rest looking like they answered nothing.
            if let Some(parent) = parent {
                builder = builder.tag("+reply", Some(parent.to_string()));
            }
            let Ok(line) = builder.build() else { continue };
            let ticket = self.send_line(line.to_line());

            let mut message = self.local_message(&filed, kind, piece);
            message.reply_to = parent.map(str::to_string);
            // Queued is not sent. The rate limiter can hold this line for the
            // better part of a minute behind a paste, and `on_written` is what
            // says it left — on a server that echoes and on one that does not.
            message.delivery = Delivery::Pending;
            self.track_pending(ticket, label, message.clone());
            copies.push(message);
        }
        copies
    }

    /// How many bytes of text fit once the server has prepended the mask it
    /// will put on the copy everyone else receives.
    fn wire_budget(&self, command: &str, target: &str, action: bool) -> usize {
        let user = self.user.as_deref().map_or(10, str::len);
        let host = self.host.as_deref().map_or(63, str::len);
        let prefix = 1 + self.nick.len() + 1 + user + 1 + host + 1;
        let envelope = command.len() + 1 + target.len() + 2 + 2;
        let ctcp = if action { "\u{1}ACTION \u{1}".len() } else { 0 };
        MAX_MESSAGE_BYTES
            .saturating_sub(prefix + envelope + ctcp)
            .max(1)
    }

    fn qualify_channel(&self, name: &str) -> String {
        match self.isupport.is_channel(name) {
            true => name.to_string(),
            false => {
                let marker = self.isupport.chantypes.chars().next().unwrap_or('#');
                format!("{marker}{name}")
            }
        }
    }
}

/// Named once, because the command, the form behind it and the reply handler
/// all ask about the same capability.
pub(crate) const REGISTRATION: &str = "draft/account-registration";

/// Named once, for the command and the reply handler both.
pub(crate) const REDACTION: &str = "draft/message-redaction";

/// Whether the capability's value carries this key. The value is a
/// comma-separated list whose items are a bare key or `key=value`.
fn offers(value: Option<&str>, key: &str) -> bool {
    let Some(value) = value else {
        return false;
    };
    value.split(',').any(|item| {
        let name = item.split_once('=').map_or(item, |(name, _)| name);
        name.trim().eq_ignore_ascii_case(key)
    })
}

/// A nickname becomes the mask that bans whoever is answering to it. Anything
/// already carrying `!`, `@` or `*` is a mask somebody wrote out, and is theirs
/// rather than this function's to get right.
fn ban_mask(argument: &str) -> String {
    match argument.contains(['!', '@', '*']) {
        true => argument.to_string(),
        false => format!("{argument}!*@*"),
    }
}

/// The commands ircx answers itself. A plugin cannot take one of these over:
/// the routing in `plugins.rs` looks here first. Every name in the match in
/// `dispatch` belongs in this list, or a plugin declaring that name steals it.
pub(crate) const BUILTIN: &[&str] = &[
    "join", "j", "part", "leave", "msg", "notice", "ctcp", "react", "unreact", "me", "query",
    "nick", "topic", "mode", "kick", "invite", "list", "whois", "whowas", "away", "ignore",
    "unignore", "watch", "quit", "raw", "quote", "close", "help", "back", "verify", "kickban",
    "redact", "op", "deop", "voice", "devoice", "ban", "unban", "names", "cycle", "knock", "oper",
];

pub(crate) fn is_builtin(name: &str) -> bool {
    BUILTIN.contains(&name)
}

/// The command and arguments in `/name args`, lowercased as `dispatch` reads
/// them. `None` for ordinary text and for `//` — an escaped leading slash.
pub(crate) fn slash_command(input: &str) -> Option<(String, &str)> {
    let rest = input.strip_prefix('/')?;
    if rest.starts_with('/') {
        return None;
    }
    let (name, args) = rest.split_once(' ').unwrap_or((rest, ""));
    match name.is_empty() {
        true => None,
        false => Some((name.to_ascii_lowercase(), args.trim())),
    }
}

/// A connect command that names something ircx answers itself, as composer
/// input — or `None` for the rest, which stay protocol lines.
///
/// Both spellings reach the same place, because both are written: a perform
/// list is where people paste `/msg nickserv identify …` from another client,
/// and where they write bare `MODE syk +i` because it is a protocol line.
///
/// Only builtins are taken. A perform list is also where raw lines live, and
/// sending those through `dispatch` would have it reject every command it has
/// no arm for — which is most of IRC.
pub(crate) fn connect_builtin(line: &str) -> Option<String> {
    let line = line.trim().trim_start_matches('/');
    let (name, _) = line.split_once(' ').unwrap_or((line, ""));
    is_builtin(&name.to_ascii_lowercase()).then(|| format!("/{line}"))
}

/// A configured connect command as the protocol line to send, taking a leading
/// slash off so `/mode sykk +i` and `MODE sykk +i` both work.
pub(crate) fn connect_command(line: &str) -> Option<String> {
    let line = line.trim().trim_start_matches('/');
    if line.is_empty() {
        return None;
    }
    let (command, args) = line.split_once(' ').unwrap_or((line, ""));
    let params: Vec<&str> = match args.split_once(" :") {
        Some((head, trailing)) => head
            .split_whitespace()
            .chain(std::iter::once(trailing))
            .collect(),
        None => args.split_whitespace().collect(),
    };
    build(&command.to_ascii_uppercase(), &params)
}
