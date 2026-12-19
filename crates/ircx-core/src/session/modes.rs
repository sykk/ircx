//! Channel modes and the ban, exception, invite and quiet lists.

use super::*;

impl SessionState {
    pub(super) fn on_channel_modes(&mut self, params: &[String]) {
        let Some(name) = params.first() else { return };
        let modes = params
            .get(1)
            .map(|modes| modes.trim_start_matches('+').to_string())
            .unwrap_or_default();
        let key = self.fold(name);
        let Some(channel) = self.channels.get_mut(&key) else {
            return;
        };
        channel.modes = modes;
        self.emit_channel(&key);
    }

    /// `367 <me> <channel> <mask> [<who> <set-at>]`, and the same shape under
    /// `348` and `346`, with the leading target already stripped by the numeric
    /// dispatch.
    ///
    /// A row apiece rather than one collected list like `/list`: the reader
    /// asked what is banned in the channel they are in, and the answer belongs
    /// beside the rest of what has happened to it.
    pub(super) fn on_mode_list(&mut self, list: ModeList, params: &[String], message: &Message) {
        let (Some(channel), Some(mask)) = (params.first(), params.get(1)) else {
            return;
        };
        // Ergo sends the whole `nick!user@host` and Libera a bare nick, which
        // is the difference `333` has and the same answer: a mask inside a
        // sentence is noise.
        let who = params
            .get(2)
            .map(|who| who.split('!').next().unwrap_or(who))
            .filter(|who| !who.trim().is_empty());
        let when = params
            .get(3)
            .and_then(|epoch| rfc3339(epoch))
            .as_deref()
            .and_then(readable);
        let (target, name) = self.mode_list_target(channel);
        let entry = format!("`{mask}` {}", list.entry(&name));
        let sentence = match (who, when) {
            (Some(who), Some(when)) => format!("{entry} — set by {who} on {when}"),
            (Some(who), None) => format!("{entry} — set by {who}"),
            (None, Some(when)) => format!("{entry} — set on {when}"),
            (None, None) => entry,
        };
        self.mode_lists_answered.insert((self.fold(channel), list));
        let note = self.chat_message(message, &target, MessageKind::Server, sentence);
        self.append(note);
    }

    /// `368`, and the two like it. The entries have already said everything
    /// there is to say, so this speaks only for a list nothing came under —
    /// where the server's own line is `#ircx :End of list` and a question
    /// answered with that alone reads as one that failed.
    pub(super) fn on_end_of_mode_list(
        &mut self,
        list: ModeList,
        params: &[String],
        message: &Message,
    ) {
        let Some(channel) = params.first() else {
            return;
        };
        if self.mode_lists_answered.remove(&(self.fold(channel), list)) {
            return;
        }
        let (target, name) = self.mode_list_target(channel);
        let note = self.chat_message(message, &target, MessageKind::Server, list.empty(&name));
        self.append(note);
    }

    /// Where the answer goes, and what it calls the channel: the conversation
    /// while the reader is in it, under the spelling they joined by rather than
    /// the one the numeric came back with, and the server tab otherwise — a
    /// list can be asked for about a channel nobody has open.
    pub(super) fn mode_list_target(&self, channel: &str) -> (String, String) {
        match self.channels.get(&self.fold(channel)) {
            Some(held) => (held.name.clone(), held.name.clone()),
            None => (SERVER_TARGET.to_string(), channel.to_string()),
        }
    }

    pub(super) fn handle_mode(&mut self, message: &Message) {
        let Some(target) = message.param(0).map(str::to_string) else {
            return;
        };
        let sender = self.sender_of(message);
        let arguments: Vec<String> = message.params.iter().skip(1).cloned().collect();

        if !self.isupport.is_channel(&target) {
            // Without the nick, which the row draws from the sender: a mode on
            // yourself is noted as your own message.
            let text = format!("set {}", arguments.join(" "));
            self.note(SERVER_TARGET, MessageKind::Mode, text);
            return;
        }

        let key = self.fold(&target);
        let mut rest = arguments.iter().skip(1);
        let mut adding = true;
        let mut touched = Vec::new();
        // What to say, and about whom. A standing on a member is about that
        // member: the digest counts "1 took ops" and the reader wants to know
        // who now holds it, not who handed it over. Everything else is about
        // the channel and stays with whoever changed it.
        let mut said: Vec<(Sender, String)> = Vec::new();
        let mut channel_modes: Vec<(char, bool)> = Vec::new();

        for letter in arguments
            .first()
            .map(String::as_str)
            .unwrap_or_default()
            .chars()
        {
            match letter {
                '+' => adding = true,
                '-' => adding = false,
                _ => {
                    let argument = self
                        .isupport
                        .takes_argument(letter, adding)
                        .then(|| rest.next())
                        .flatten();
                    match (self.isupport.prefix_for_mode(letter), argument) {
                        (Some(prefix), Some(nick)) => {
                            let folded = self.fold(nick);
                            if let Some(member) = self
                                .channels
                                .get_mut(&key)
                                .and_then(|channel| channel.members.get_mut(&folded))
                            {
                                set_prefix(member, prefix, adding);
                                touched.push(folded);
                            }
                            said.push((self.member_sender(nick), standing(letter, adding)));
                        }
                        _ => {
                            self.set_channel_mode(&key, letter, adding);
                            channel_modes.push((letter, adding));
                        }
                    }
                }
            }
        }

        for letter in channel_modes {
            said.push((sender.clone(), channel_rule(letter.0, letter.1)));
        }
        // A MODE line carrying nothing this client could read still happened,
        // and saying so beats drawing the channel changing with no line for it.
        if said.is_empty() {
            said.push((sender, format!("set {}", arguments.join(" "))));
        }

        for (who, what) in said {
            let mut chat = self.chat_message(message, &target, MessageKind::Mode, what);
            chat.sender = who;
            self.append(chat);
        }
        for folded in touched {
            self.sort_member_prefixes(&key, &folded);
            self.emit_member(&key, &folded);
        }
        self.emit_channel(&key);
    }

    pub(super) fn set_channel_mode(&mut self, key: &str, letter: char, adding: bool) {
        let Some(channel) = self.channels.get_mut(key) else {
            return;
        };
        match adding {
            true if !channel.modes.contains(letter) => channel.modes.push(letter),
            false => channel.modes.retain(|current| current != letter),
            true => {}
        }
    }
}
