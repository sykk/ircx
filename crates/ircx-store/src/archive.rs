//! The message archive: writing messages and what happens to them, reading history back, retention, export and deletion.

use super::*;

impl Store {
    /// Messages already in the archive are skipped, so replaying history over
    /// an existing timeline is a no-op rather than a second copy.
    pub fn append_messages(&self, messages: &[ChatMessage]) -> Result<(), StoreError> {
        let mut conn = self.writing();
        let tx = conn.transaction()?;
        // A conversation set to keep nothing is not written and then swept: a
        // window of zero is somebody saying they do not want the record, and
        // written-then-deleted is not that. Looked up per conversation rather
        // than per message, since a batch is almost always one. #249.
        let mut asked: Vec<(String, String, bool)> = Vec::new();
        for message in messages {
            let keeping = match asked.iter().find(|(network, target, _)| {
                network == &message.network && target == &message.target
            }) {
                Some((_, _, keeping)) => *keeping,
                None => {
                    let keeping = keeps_anything(&tx, &message.network, &message.target)?;
                    asked.push((message.network.clone(), message.target.clone(), keeping));
                    keeping
                }
            };
            if keeping {
                message::insert(&tx, message)?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Applies what a server echo added to a message already archived: its
    /// delivery state, the server's msgid and time, the tags it arrived with.
    /// Silently does nothing when the message is not in the archive.
    pub fn update_message(&self, message: &ChatMessage) -> Result<(), StoreError> {
        message::confirm(&self.writing(), message)
    }

    /// When this conversation was last heard from, which is where a server-side
    /// backfill picks up. `None` when the archive holds nothing the server
    /// stamped.
    ///
    /// Client-stamped rows are ignored: this is a point in the server's own
    /// record, and a line this machine timestamped is a point in its clock. A
    /// fast clock would otherwise ask for the gap from after the messages in
    /// it. The session applies the same rule to what arrives live, so a rejoin
    /// and a relaunch ask from the same place.
    ///
    /// So are joins and quits, for the reason #565 gives: the join that ends an
    /// outage is stamped after everything said during it, and a conversation
    /// resumed from it asks for a gap that starts after its own contents.
    ///
    /// Matched without case for the reason `load_history` gives below.
    pub fn newest_timestamp(
        &self,
        network: &str,
        target: &str,
    ) -> Result<Option<String>, StoreError> {
        let conn = self.reading();
        let mut stmt = conn.prepare(
            r#"SELECT timestamp FROM messages
             WHERE network = ?1 AND target = ?2 COLLATE NOCASE
               AND timestamp_is_local = 0
               AND kind IN ('"privmsg"', '"notice"', '"action"')
             ORDER BY timestamp DESC, id DESC
             LIMIT 1"#,
        )?;
        let mut rows = stmt.query(params![network, target])?;
        match rows.next()? {
            Some(row) => Ok(Some(row.get(0)?)),
            None => Ok(None),
        }
    }

    /// Oldest first, so a caller can render the page in order. `before` pages
    /// backwards from the oldest message already on screen.
    ///
    /// The target is matched without case, because IRC compares targets that
    /// way and rows written before #190 hold whichever casing arrived. It is
    /// ASCII folding rather than the server's casemapping, which differs only
    /// for `[]\^` in a nick — and errs toward showing a message rather than
    /// losing one, which is the direction a reader can do something about.
    ///
    /// The two callers get two statements rather than one holding
    /// `?3 IS NULL OR m.timestamp < ?3`, which is #527. A disjunction is not
    /// something SQLite can put on the index, so that one statement started at
    /// the newest message whatever it was asked for and discarded its way down
    /// to the page — and a reader paging back paid for the whole distance
    /// again on every page. Written as a plain comparison it is a range the
    /// index serves, and the walk starts where it was asked to.
    ///
    /// The boundary is the timestamp *and* the row, which is #619. The order
    /// is total — timestamp, then rowid — and a filter naming the timestamp
    /// alone is not: every message sharing the oldest held one's millisecond
    /// falls between the page and the window, and the next ask names a bound
    /// that has moved past them. They stay in the archive, unreachable. The
    /// rowid is looked up rather than sent because the caller has the msgid
    /// and not the row, exactly as `load_history_around` does it below.
    ///
    /// This disjunction is not the one #527 was about. That one asked whether
    /// the *parameter* was null, which left SQLite nothing to seek to; this one
    /// is bounded above either way, and the planner reads `timestamp <= ?3` out
    /// of it and serves the same index seek as the plain comparison did.
    pub fn load_history(&self, req: &HistoryRequest) -> Result<Vec<ChatMessage>, StoreError> {
        let conn = self.reading();
        let boundary = match (&req.before, &req.before_id) {
            (Some(_), Some(id)) => conn
                .query_row(
                    "SELECT id FROM messages
                     WHERE network = ?1 AND target = ?2 COLLATE NOCASE AND message_id = ?3",
                    params![req.network, req.target, id],
                    |row| row.get::<_, i64>(0),
                )
                .optional()?,
            _ => None,
        };

        let sql = match (&req.before, boundary) {
            (Some(_), Some(_)) => format!(
                "SELECT {columns}
                 FROM messages m
                 WHERE m.network = ?1 AND m.target = ?2 COLLATE NOCASE
                   AND (m.timestamp < ?3 OR (m.timestamp = ?3 AND m.id < ?4))
                 ORDER BY m.timestamp DESC, m.id DESC
                 LIMIT ?5",
                columns = message::COLUMNS,
            ),
            (Some(_), None) => format!(
                "SELECT {columns}
                 FROM messages m
                 WHERE m.network = ?1 AND m.target = ?2 COLLATE NOCASE
                   AND m.timestamp < ?3
                 ORDER BY m.timestamp DESC, m.id DESC
                 LIMIT ?4",
                columns = message::COLUMNS,
            ),
            (None, _) => format!(
                "SELECT {columns}
                 FROM messages m
                 WHERE m.network = ?1 AND m.target = ?2 COLLATE NOCASE
                 ORDER BY m.timestamp DESC, m.id DESC
                 LIMIT ?3",
                columns = message::COLUMNS,
            ),
        };

        let mut stmt = conn.prepare(&sql)?;
        let mut rows = match (&req.before, boundary) {
            (Some(before), Some(row_id)) => {
                stmt.query(params![req.network, req.target, before, row_id, req.limit])?
            }
            (Some(before), None) => {
                stmt.query(params![req.network, req.target, before, req.limit])?
            }
            (None, _) => stmt.query(params![req.network, req.target, req.limit])?,
        };
        let mut page = Vec::new();
        while let Some(row) = rows.next()? {
            page.push(message::from_row(row)?);
        }
        message::attach_reactions(&conn, &mut page)?;
        message::attach_annotations(&conn, &mut page)?;
        message::attach_raised(&conn, &mut page)?;
        page.reverse();
        Ok(page)
    }

    pub fn load_history_around(
        &self,
        network: &str,
        target: &str,
        message_id: &str,
        limit: u32,
    ) -> Result<Vec<ChatMessage>, StoreError> {
        let conn = self.reading();
        let pivot: Option<(String, i64)> = conn
            .query_row(
                "SELECT timestamp, id FROM messages
                 WHERE network = ?1 AND target = ?2 COLLATE NOCASE AND message_id = ?3",
                params![network, target, message_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((timestamp, row_id)) = pivot else {
            return Ok(Vec::new());
        };

        let before_limit = limit / 2 + 1;
        let after_limit = limit.saturating_sub(before_limit);
        let before_sql = format!(
            "SELECT {columns} FROM messages m
             WHERE m.network = ?1 AND m.target = ?2 COLLATE NOCASE
               AND (m.timestamp < ?3 OR (m.timestamp = ?3 AND m.id <= ?4))
             ORDER BY m.timestamp DESC, m.id DESC LIMIT ?5",
            columns = message::COLUMNS,
        );
        let after_sql = format!(
            "SELECT {columns} FROM messages m
             WHERE m.network = ?1 AND m.target = ?2 COLLATE NOCASE
               AND (m.timestamp > ?3 OR (m.timestamp = ?3 AND m.id > ?4))
             ORDER BY m.timestamp, m.id LIMIT ?5",
            columns = message::COLUMNS,
        );

        let mut before_stmt = conn.prepare(&before_sql)?;
        let mut before_rows =
            before_stmt.query(params![network, target, timestamp, row_id, before_limit])?;
        let mut messages = Vec::new();
        while let Some(row) = before_rows.next()? {
            messages.push(message::from_row(row)?);
        }
        messages.reverse();

        let mut after_stmt = conn.prepare(&after_sql)?;
        let mut after_rows =
            after_stmt.query(params![network, target, timestamp, row_id, after_limit])?;
        while let Some(row) = after_rows.next()? {
            messages.push(message::from_row(row)?);
        }
        message::attach_reactions(&conn, &mut messages)?;
        message::attach_annotations(&conn, &mut messages)?;
        message::attach_raised(&conn, &mut messages)?;
        Ok(messages)
    }

    /// Records one reaction, or takes it back. `msgid` need not be a message
    /// the archive holds: the row waits for one, which is what lets a reaction
    /// to something said before this client connected survive.
    ///
    /// Adding a reaction someone already holds changes nothing, and taking
    /// back one they never sent is not an error. A server can deliver either
    /// line twice.
    pub fn set_reaction(
        &self,
        network: &str,
        msgid: &str,
        nick: &str,
        emoji: &str,
        active: bool,
    ) -> Result<(), StoreError> {
        message::set_reaction(&self.writing(), network, msgid, nick, emoji, active)
    }

    /// Takes the words out of a message and records who withdrew it.
    ///
    /// The row stays and the text is blanked, which is what puts the words out
    /// of reach: `messages_fts` and `messages_substr` both have `AFTER UPDATE`
    /// triggers, so the two search indexes follow with nothing further to
    /// write. Deleting the row would take with it the evidence that a message
    /// was ever there, and a conversation that silently changes shape is one
    /// the reader cannot trust.
    ///
    /// A `msgid` the archive does not hold is not an error. A redaction can
    /// name a message from before this client was watching, and answering that
    /// with a failure would put a line in the log about a message nobody has.
    pub fn redact_message(&self, network: &str, msgid: &str, by: &str) -> Result<(), StoreError> {
        self.writing().execute(
            "UPDATE messages SET text = '', redacted_by = ?3
             WHERE network = ?1 AND (server_msgid = ?2 OR message_id = ?2)",
            params![network, msgid, by],
        )?;
        Ok(())
    }

    /// Records what a plugin said about a message, replacing what that plugin
    /// said before. `msgid` need not be a message the archive holds — the row
    /// waits for one, exactly as a reaction's does.
    pub fn set_annotation(
        &self,
        network: &str,
        msgid: &str,
        plugin: &str,
        text: &str,
    ) -> Result<(), StoreError> {
        message::set_annotation(&self.writing(), network, msgid, plugin, text)
    }

    /// Records that a rule thought this message worth interrupting the user
    /// for. Recording it twice is recording it once, and there is nothing to
    /// record for a message a rule passed over: a rule raises and cannot lower.
    pub fn set_raised(&self, network: &str, msgid: &str, plugin: &str) -> Result<(), StoreError> {
        message::set_raised(&self.writing(), network, msgid, plugin)
    }

    /// `target` of `None` sets the network default. `days` of `None` keeps
    /// messages forever, and as a target override it outranks the default.
    pub fn set_retention(
        &self,
        network: &str,
        target: Option<&str>,
        days: Option<u32>,
    ) -> Result<(), StoreError> {
        self.writing().execute(
            "INSERT INTO retention (network, target, days) VALUES (?1, ?2, ?3)
             ON CONFLICT (network, target) DO UPDATE SET days = excluded.days",
            params![network, target.unwrap_or(DEFAULT_TARGET), days],
        )?;
        Ok(())
    }

    /// What rule is written down for this conversation, or for the network when
    /// `target` is `None`.
    ///
    /// Two levels of absence, and they mean different things: no row at all is
    /// "nothing said about this", and a row holding `NULL` is "keep forever",
    /// which as an override beats the network's own window.
    pub fn retention(
        &self,
        network: &str,
        target: Option<&str>,
    ) -> Result<Option<Option<u32>>, StoreError> {
        self.reading()
            .query_row(
                "SELECT days FROM retention WHERE network = ?1 AND target = ?2",
                params![network, target.unwrap_or(DEFAULT_TARGET)],
                |row| row.get::<_, Option<u32>>(0),
            )
            .optional()
            .map_err(StoreError::from)
    }

    /// Deletes everything past its retention window and returns how many
    /// messages went. A no-op when nothing has expired, so it is safe on
    /// every startup.
    pub fn prune(&self) -> Result<u64, StoreError> {
        // CASE, not COALESCE: a target row with NULL days means keep forever
        // and has to beat the network default rather than fall through to it.
        // Comparing against a NULL window is never true, so those rows stay.
        const EXPIRED: &str = "SELECT m.id
                 FROM messages m
                 LEFT JOIN retention t ON t.network = m.network
                     AND t.target = m.target COLLATE NOCASE
                 LEFT JOIN retention n ON n.network = m.network AND n.target = ''
                 WHERE m.timestamp < strftime(
                     '%Y-%m-%dT%H:%M:%SZ',
                     'now',
                     '-' || (CASE WHEN t.network IS NOT NULL THEN t.days ELSE n.days END) || ' days'
                 )";
        let mut conn = self.writing();
        let tx = conn.transaction()?;
        take_what_messages_owned(
            &tx,
            &format!(
                "SELECT e.network, e.server_msgid, e.message_id FROM messages e
                  WHERE e.id IN ({EXPIRED})"
            ),
            [],
        )?;
        let deleted = tx.execute(&format!("DELETE FROM messages WHERE id IN ({EXPIRED})"), [])?;
        tx.commit()?;
        Ok(deleted as u64)
    }

    /// JSON Lines, oldest first: one serialised `ChatMessage` per line, which
    /// keeps the export lossless and re-readable.
    pub fn export_target(
        &self,
        network: &str,
        target: &str,
        out: &mut dyn Write,
    ) -> Result<(), StoreError> {
        let sql = format!(
            "SELECT {columns}
             FROM messages m
             WHERE m.network = ?1 AND m.target = ?2 COLLATE NOCASE
             ORDER BY m.timestamp, m.id",
            columns = message::COLUMNS,
        );

        let conn = self.walking();
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(params![network, target])?;
        while let Some(row) = rows.next()? {
            let mut message = message::from_row(row)?;
            message::attach_reactions(&conn, std::slice::from_mut(&mut message))?;
            let line = serde_json::to_string(&message)?;
            out.write_all(line.as_bytes())?;
            out.write_all(b"\n")?;
        }
        Ok(())
    }

    /// Every conversation on one network, oldest first.
    pub fn export_network(&self, network: &str, out: &mut dyn Write) -> Result<(), StoreError> {
        let sql = format!(
            "SELECT {columns}
             FROM messages m
             WHERE m.network = ?1
             ORDER BY m.timestamp, m.id",
            columns = message::COLUMNS,
        );

        let conn = self.walking();
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(params![network])?;
        while let Some(row) = rows.next()? {
            let mut message = message::from_row(row)?;
            message::attach_reactions(&conn, std::slice::from_mut(&mut message))?;
            let line = serde_json::to_string(&message)?;
            out.write_all(line.as_bytes())?;
            out.write_all(b"\n")?;
        }
        Ok(())
    }

    /// How much conversation is on disk: how many messages, and what the
    /// database costs to keep.
    ///
    /// The size is the file's rather than the messages': indexes and the
    /// full-text table are most of what an archive weighs, and a number that
    /// left them out would be wrong in the direction that matters.
    pub fn archive_size(&self) -> Result<ArchiveSize, StoreError> {
        let conn = self.reading();
        let messages: u64 =
            conn.query_row("SELECT count(*) FROM messages", [], |row| row.get(0))?;
        let pages: u64 = conn.query_row("PRAGMA page_count", [], |row| row.get(0))?;
        let page_size: u64 = conn.query_row("PRAGMA page_size", [], |row| row.get(0))?;
        Ok(ArchiveSize {
            messages,
            bytes: pages * page_size,
        })
    }

    /// Every conversation, oldest first, in the format `export_target` writes.
    pub fn export_everything(&self, out: &mut dyn Write) -> Result<(), StoreError> {
        let sql = format!(
            "SELECT {columns}
             FROM messages m
             ORDER BY m.timestamp, m.id",
            columns = message::COLUMNS,
        );
        let conn = self.walking();
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let mut message = message::from_row(row)?;
            message::attach_reactions(&conn, std::slice::from_mut(&mut message))?;
            let line = serde_json::to_string(&message)?;
            out.write_all(line.as_bytes())?;
            out.write_all(b"\n")?;
        }
        Ok(())
    }

    /// Every message this client has kept, and everything hanging off one.
    ///
    /// Networks, credentials and which conversations were open are left alone:
    /// this is the archive rather than the account, and somebody clearing what
    /// was said is not asking to be logged out.
    pub fn delete_everything(&self) -> Result<(), StoreError> {
        let mut conn = self.writing();
        let tx = conn.transaction()?;
        // Messages first: the FTS triggers hang off that table, and the rest
        // are rows keyed by a msgid that will no longer name anything.
        for table in ["messages", "drafts", "reactions", "annotations", "raised"] {
            tx.execute(&format!("DELETE FROM {table}"), [])?;
        }
        tx.commit()?;
        // A delete leaves the rows in the file's free pages, where anybody
        // reading the bytes still finds them and where the size on disk still
        // counts them. Somebody clearing an archive means the words to be gone,
        // so the file is rewritten without them. Outside the transaction
        // because SQLite will not vacuum inside one.
        conn.execute_batch("VACUUM")?;
        Ok(())
    }

    pub fn delete_target(&self, network: &str, target: &str) -> Result<(), StoreError> {
        let mut conn = self.writing();
        let tx = conn.transaction()?;
        take_what_messages_owned(
            &tx,
            "SELECT network, server_msgid, message_id FROM messages
              WHERE network = ?1 AND target = ?2 COLLATE NOCASE",
            params![network, target],
        )?;
        tx.execute(
            "DELETE FROM messages WHERE network = ?1 AND target = ?2 COLLATE NOCASE",
            params![network, target],
        )?;
        tx.execute(
            "DELETE FROM drafts WHERE network = ?1 AND target = ?2 COLLATE NOCASE",
            params![network, target],
        )?;
        tx.commit()?;
        conn.execute_batch("VACUUM")?;
        Ok(())
    }

    pub fn delete_network_archive(&self, network: &str) -> Result<(), StoreError> {
        let mut conn = self.writing();
        let tx = conn.transaction()?;
        take_what_messages_owned(
            &tx,
            "SELECT network, server_msgid, message_id FROM messages
              WHERE network = ?1",
            params![network],
        )?;
        tx.execute("DELETE FROM messages WHERE network = ?1", params![network])?;
        tx.execute("DELETE FROM drafts WHERE network = ?1", params![network])?;
        tx.commit()?;
        conn.execute_batch("VACUUM")?;
        Ok(())
    }
}

/// Takes the reactions, annotations and raised marks of the messages `owned`
/// selects, before those messages go. A reaction names the server's msgid;
/// annotations and raises name the id the window drew, which stays local when
/// an echo later adds a server msgid. One still waiting for a message that never
/// arrived keeps waiting — arrival-before-archive is why these tables have no
/// foreign key.
fn take_what_messages_owned(
    tx: &rusqlite::Transaction,
    owned: &str,
    params: impl rusqlite::Params + Clone,
) -> Result<(), StoreError> {
    tx.execute(
        &format!(
            "WITH owned(network, server_msgid, message_id) AS ({owned})
             DELETE FROM reactions WHERE (network, msgid) IN (
                 SELECT network, server_msgid FROM owned WHERE server_msgid IS NOT NULL
             )"
        ),
        params.clone(),
    )?;
    for table in ["annotations", "raised"] {
        tx.execute(
            &format!(
                "WITH owned(network, server_msgid, message_id) AS ({owned})
                 DELETE FROM {table} WHERE (network, msgid) IN (
                     SELECT network, message_id FROM owned
                 )"
            ),
            params.clone(),
        )?;
    }
    Ok(())
}

/// Whether this conversation is written down at all.
///
/// The same precedence `prune` uses and for the same reason: a target row beats
/// the network's, and a row holding `NULL` means keep forever rather than
/// falling through to the default.
fn keeps_anything(conn: &Connection, network: &str, target: &str) -> Result<bool, StoreError> {
    let days: Option<Option<u32>> = conn
        .query_row(
            "SELECT CASE WHEN t.network IS NOT NULL THEN t.days ELSE n.days END
             FROM (SELECT 1) one
             LEFT JOIN retention t ON t.network = ?1 AND t.target = ?2 COLLATE NOCASE
             LEFT JOIN retention n ON n.network = ?1 AND n.target = ''",
            params![network, target],
            |row| row.get(0),
        )
        .optional()?
        .flatten()
        .map(Some)
        .or(Some(None));
    Ok(!matches!(days, Some(Some(0))))
}
