//! CHATHISTORY paging, gaps, backfill and read markers from the server.

use super::*;

impl SessionState {
    /// One conversation named by a `TARGETS` answer.
    ///
    /// Channels are passed over: one this client joins is asked about on the
    /// way in, and being told a channel the user is not in has been busy is not
    /// the same as having missed something.
    pub(super) fn handle_chathistory(&mut self, message: &Message) {
        if !message
            .param(0)
            .is_some_and(|word| word.eq_ignore_ascii_case("TARGETS"))
        {
            return;
        }
        let (Some(target), Some(spoken_at)) = (message.param(1), message.param(2)) else {
            return;
        };
        if self.isupport.is_channel(target) {
            return;
        }
        let (target, spoken_at) = (target.to_string(), spoken_at.to_string());
        let key = self.fold(&target);
        // Already current on this one: the archive holds something at least as
        // recent, so there is nothing here to fetch.
        if self
            .archived
            .get(&key)
            .is_some_and(|held| held.as_str() >= spoken_at.as_str())
        {
            return;
        }
        self.touch_query(&target, None);
        // Whatever comes back was missed. This conversation is here because the
        // server said somebody spoke in it while nobody was listening, so #223's
        // rule applies even where there is no archive to fill a gap between —
        // a first page of a conversation you were told you missed is not a
        // conversation you have only just met.
        if self.backfill(&target) {
            self.gap_fills.entry(key).or_default();
        }
    }

    /// How much history one request may ask for: the smaller of what the server
    /// said it would answer with and the page this client reads.
    pub(crate) fn page_limit(&self) -> u32 {
        self.isupport
            .chathistory
            .map_or(history::PAGE, |max| max.min(history::PAGE))
    }

    /// Asks for the page behind the oldest message a reader is holding, and
    /// answers with the label that will name it.
    ///
    /// `labeled-response` is required as well as `draft/chathistory`, and this
    /// is the one place in the client where a missing capability costs a
    /// feature rather than changing how it works. A gap fill and a page back
    /// are both `chathistory` batches naming the same conversation, and without
    /// a label on the answer the client cannot say which of the two arrived —
    /// which would leave it walking forwards through history the reader
    /// already has, counting it as unread. Asking nothing is the honest
    /// degrade. Every server with `draft/chathistory` this project has met
    /// grants both.
    pub fn page_back(
        &mut self,
        target: &str,
        from: &str,
        msgid: Option<&str>,
        ask: String,
    ) -> (PageBack, Vec<Action>) {
        (
            self.ask_for_page_back(target, from, msgid, ask),
            self.drain(),
        )
    }

    pub(super) fn ask_for_page_back(
        &mut self,
        target: &str,
        from: &str,
        msgid: Option<&str>,
        ask: String,
    ) -> PageBack {
        if !self.caps.is_enabled("draft/chathistory") || !self.caps.is_enabled("labeled-response") {
            return PageBack::Refused;
        }
        let limit = self.page_limit();
        if limit == 0 {
            return PageBack::Refused;
        }
        // The conversation's own first page is still coming and is the answer
        // to this. #486.
        if self.first_pages.contains(&self.fold(target)) {
            return PageBack::Deferred;
        }
        let label = self.next_label();
        let resume = history::Resume {
            timestamp: from,
            msgid,
        };
        let Some(line) = history::before(target, resume, limit, Some(&label)) else {
            return PageBack::Refused;
        };
        self.page_backs.insert(label.clone(), ask);
        self.send_line(line);
        PageBack::Asked(label)
    }

    /// Asks for the next page of a gap that has not been closed yet, and turns
    /// the walk round half way through the budget.
    ///
    /// Forward first, from the archive's watermark, because that is what
    /// continues where the reader stopped reading and because nearly every gap
    /// closes inside one page. `AFTER` answers oldest-first, so a full page is
    /// the *start* of what was missed and the rest is still out there. #239.
    ///
    /// Pages still coming back full at `GAP_FORWARD` are a gap too wide to fetch
    /// whole, and the walk turns round: it asks for the newest page the
    /// conversation has and works back until it meets what the forward half
    /// already fetched. What the cap costs is then the middle of the gap rather
    /// than the stretch running up to the conversation happening now. #520.
    ///
    /// Each request resumes from an end of the page that just arrived and never
    /// from the conversation's watermark: that moves with every message
    /// including the live ones, so a channel that says anything mid-flight
    /// pushes it to now — which asks for the gap from after the end of it and
    /// silently skips the rest. Found against a real server, where the second
    /// request went out stamped later than the whole backlog it was chasing.
    pub(crate) fn continue_gap(&mut self, target: &str, page: &GapPage) {
        let key = self.fold(target);
        let walked = self.gap_fills.remove(&key).unwrap_or_default();
        let pages = walked.pages + 1;
        // The two halves have met. Everything from where the reader stopped
        // reading to now is held, there is no hole to say anything about, and
        // whatever budget is left goes unspent.
        if walked
            .frontier
            .as_deref()
            .is_some_and(|frontier| page.oldest.as_str() <= frontier)
        {
            return;
        }
        let limit = self.page_limit();
        let line = match &walked.frontier {
            None if pages < history::GAP_FORWARD => history::request(
                target,
                Some(history::Resume {
                    timestamp: &page.newest,
                    msgid: page.newest_msgid.as_deref(),
                }),
                limit,
            ),
            // Half the budget gone and the pages still full. The near end of the
            // gap is wherever the conversation is now, and the most recent page
            // is the only way to ask for that: there is no selector for "now"
            // and the client cannot name a message it has never been sent.
            None => history::request(target, None, limit),
            Some(_) if pages >= history::GAP_PAGES => {
                self.note_gap(target, pages * limit, &page.oldest);
                return;
            }
            Some(_) => history::before(
                target,
                history::Resume {
                    timestamp: &page.oldest,
                    msgid: page.oldest_msgid.as_deref(),
                },
                limit,
                None,
            ),
        };
        let Some(line) = line else {
            return;
        };
        // Named as the walk turns round: the newest message the forward half
        // fetched, which is the far side of the hole and what the backward half
        // is closing towards.
        let frontier = walked
            .frontier
            .or_else(|| (pages >= history::GAP_FORWARD).then(|| page.newest.clone()));
        self.gap_fills.insert(key, GapFill { pages, frontier });
        self.send_line(line);
    }

    /// The one case where the client knows it is behind, said where it is
    /// behind.
    ///
    /// Stamped a millisecond ahead of the oldest message the walk brought back
    /// from the near end, so the row is drawn at the hole. Said at the bottom of
    /// the conversation instead — which is where `note` puts it, on the clock —
    /// it explains a discontinuity the reader meets a screen or two above it and
    /// reads across as if the conversation ran on.
    pub(super) fn note_gap(&mut self, target: &str, fetched: u32, below: &str) {
        let at = history::just_before(below).unwrap_or_else(crate::message::now);
        self.note_at(
            target,
            MessageKind::Client,
            format!(
                "This conversation moved faster than ircx caught up with: \
                 {fetched} messages of it were fetched, and what was said \
                 between here and the message above was not."
            ),
            at,
        );
    }

    /// A server that did not grant the capability is asked for nothing, and the
    /// archive stays the whole history there is.
    ///
    /// Asking for the gap and asking for a first page are different questions
    /// with different answers, and the difference is remembered: what fills a
    /// gap was missed, and what arrives on a first sight of a conversation was
    /// never anybody's to miss. #223.
    pub(super) fn backfill(&mut self, target: &str) -> bool {
        if !self.caps.is_enabled("draft/chathistory") {
            return false;
        }
        let limit = self.page_limit();
        // A server can say it will answer with nothing, and asking anyway is a
        // request that can only be refused.
        if limit == 0 {
            return false;
        }
        let key = self.fold(target);
        let since = self.archived.get(&key).cloned();
        // A timestamp even where the archive holds a msgid for that message: the
        // watermark can be old enough that the server no longer has the message
        // it names, and an unknown msgid is a request that answers with nothing
        // where a timestamp always resolves to a place in the history.
        let resume = since.as_deref().map(|timestamp| history::Resume {
            timestamp,
            msgid: None,
        });
        let Some(line) = history::request(target, resume, limit) else {
            return false;
        };
        match since {
            // `or_insert` rather than `insert`: a second page of the same gap
            // keeps the count of what has already come back.
            Some(_) => {
                self.gap_fills.entry(key).or_default();
            }
            // The most recent page, which is what a conversation seen for the
            // first time has to show. Until it answers, everything behind what
            // the pane holds is what it is bringing, so a reader's own ask for
            // that is declined rather than sent (#486). A gap fill is not
            // tracked here: it reaches forward from the archive's newest, and
            // what a reader pages back for is behind its oldest.
            None => {
                self.gap_fills.remove(&key);
                self.first_pages.insert(key);
            }
        }
        self.send_line(line);
        true
    }

    pub(super) fn handle_markread(&mut self, message: &Message) {
        if !self.caps.is_enabled("draft/read-marker")
            || matches!(message.prefix, Some(Prefix::User { .. }))
        {
            return;
        }
        let (Some(target), Some(parameter)) = (message.param(0), message.param(1)) else {
            return;
        };
        let Some(timestamp) = crate::read_marker::parse(parameter) else {
            return;
        };
        let key = self.fold(target);
        if !self.channels.contains_key(&key) && !self.queries.contains_key(&key) {
            return;
        }
        if self
            .read_markers
            .get(&key)
            .is_some_and(|read| *read >= timestamp)
        {
            return;
        }
        self.read_markers.insert(key.clone(), timestamp);
        self.emit(IrcxEvent::ReadMarkerUpdated {
            network: self.config.network.clone(),
            target: target.to_string(),
            timestamp: parameter
                .strip_prefix("timestamp=")
                .unwrap_or_default()
                .to_string(),
        });

        let reaches_newest = self
            .archived
            .get(&key)
            .and_then(|value| crate::read_marker::timestamp(value))
            .is_some_and(|newest| timestamp >= newest);
        let (removed, highlights) = match self.unread_at.get_mut(&key) {
            Some(unread) => {
                let before = unread.len();
                let highlights = unread
                    .iter()
                    .filter(|item| item.timestamp <= timestamp && item.highlight)
                    .count();
                unread.retain(|item| item.timestamp > timestamp);
                ((before - unread.len()) as u32, highlights as u32)
            }
            None => (0, 0),
        };

        if let Some(channel) = self.channels.get_mut(&key) {
            let previous = (channel.unread, channel.highlights);
            if reaches_newest {
                channel.unread = 0;
                channel.highlights = 0;
            } else {
                channel.unread = channel.unread.saturating_sub(removed);
                channel.highlights = channel.highlights.saturating_sub(highlights);
                if channel.unread == 0 {
                    channel.highlights = 0;
                }
            }
            let changed = previous != (channel.unread, channel.highlights);
            if changed {
                self.emit_channel(&key);
            }
        } else if let Some(query) = self.queries.get_mut(&key) {
            let previous = query.unread;
            query.unread = if reaches_newest {
                0
            } else {
                query.unread.saturating_sub(removed)
            };
            let changed = previous != query.unread;
            if changed {
                self.emit_query(&key);
            }
        }
        if reaches_newest {
            self.unread_at.remove(&key);
        }
    }
}
