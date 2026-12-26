//! The message archive: writing messages and what happens to them, reading history back, retention, export and deletion.

use super::*;

impl Store {
    /// Messages already in the archive are skipped, so replaying history over
    /// an existing timeline is a no-op rather than a second copy.
    pub fn append_messages(&self, messages: &[ChatMessage]) -> Result<(), StoreError> {
        let mut conn = self.writing();
        let tx = conn.transaction()?;
        // A conversation set to keep nothing is not written and then swept.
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
    pub fn update_message(&self, message: &ChatMessage) -> Result<(), StoreError> {
        message::confirm(&self.writing(), message)
    }

    /// When this conversation was last heard from, which is where a server-side
    /// backfill picks up.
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

    /// The newest thing somebody said in each of `targets`, for the sidebar's
    /// preview of it. Joins, modes and the client's own notes are passed over:
    /// a preview reading "kade joined" says nothing about the conversation. A
    /// conversation with nothing said in it, or kept nowhere, is left out.
    pub fn last_lines(&self, targets: &[(String, String)]) -> Result<Vec<ChatMessage>, StoreError> {
        let conn = self.reading();
        let sql = format!(
            r#"SELECT {columns}
             FROM messages m
             WHERE m.network = ?1 AND m.target = ?2 COLLATE NOCASE
               AND m.kind IN ('"privmsg"', '"notice"', '"action"')
             ORDER BY m.timestamp DESC, m.id DESC
             LIMIT 1"#,
            columns = message::COLUMNS,
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut lines = Vec::new();
        for (network, target) in targets {
            let mut rows = stmt.query(params![network, target])?;
            if let Some(row) = rows.next()? {
                lines.push(message::from_row(row)?);
            }
        }
        Ok(lines)
    }

    /// Oldest first, so a caller can render the page in order.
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
        Ok(messages)
    }

    /// Records one reaction, or takes it back.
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
    pub fn redact_message(&self, network: &str, msgid: &str, by: &str) -> Result<(), StoreError> {
        self.writing().execute(
            "UPDATE messages SET text = '', redacted_by = ?3
             WHERE network = ?1 AND (server_msgid = ?2 OR message_id = ?2)",
            params![network, msgid, by],
        )?;
        Ok(())
    }

    /// `target` of `None` sets the network default.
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
    /// messages went.
    pub fn prune(&self) -> Result<u64, StoreError> {
        // CASE, not COALESCE: a target row with NULL days means keep forever
        // and has to beat the network default rather than fall through to it.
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
    pub fn delete_everything(&self) -> Result<(), StoreError> {
        let mut conn = self.writing();
        let tx = conn.transaction()?;
        // Messages first: the FTS triggers hang off that table, and the rest
        // are rows keyed by a msgid that will no longer name anything.
        for table in ["messages", "drafts", "reactions", "annotations", "raised"] {
            tx.execute(&format!("DELETE FROM {table}"), [])?;
        }
        tx.commit()?;
        clear_what_was_deleted(&conn)?;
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
        clear_what_was_deleted(&conn)?;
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
        clear_what_was_deleted(&conn)?;
        Ok(())
    }
}

/// Takes what was deleted out of the file, where anybody reading the bytes
/// would still find it and where the size on disk would still count it.
fn clear_what_was_deleted(conn: &Connection) -> Result<(), StoreError> {
    // The search indexes only note that a row is gone, and keep its words until
    // their segments are merged.
    for index in ["messages_fts", "messages_substr"] {
        conn.execute(
            &format!("INSERT INTO {index} ({index}) VALUES ('optimize')"),
            [],
        )?;
    }
    // The rows themselves are left in the file's free pages.
    conn.execute_batch("VACUUM")?;
    // And all of it is still in the write-ahead log. A reader in the middle of
    // something puts this off to a later checkpoint, which is no failure.
    conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
    Ok(())
}

/// Takes the reactions, annotations and raised marks of the messages `owned`
/// selects, before those messages go.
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

#[cfg(test)]
mod tests {
    use ircx_ipc::{Delivery, EncryptionState, MessageKind, MessageSource, Sender};

    use super::*;

    /// `at` is the minutes past ten on one morning, which is all the order needs.
    fn said(id: &str, target: &str, kind: MessageKind, at: u32, text: &str) -> ChatMessage {
        ChatMessage {
            id: id.into(),
            id_is_local: false,
            network: "libera".into(),
            target: target.into(),
            kind,
            sender: Sender {
                nick: "sable".into(),
                user: None,
                host: None,
                account: None,
                is_self: false,
            },
            timestamp: format!("2026-12-22T10:{at:02}:00.000Z"),
            timestamp_is_local: false,
            text: text.into(),
            tags: vec![],
            reply_to: None,
            batch: None,
            delivery: Delivery::Delivered,
            reactions: vec![],
            attachments: vec![],
            encryption: EncryptionState::Plaintext,
            raw: String::new(),
            source: MessageSource::Live,
            redacted_by: None,
        }
    }

    /// The preview is what was last said, not the join that came after it,
    /// and a conversation with nothing said is left out rather than empty.
    #[test]
    fn the_last_line_is_the_newest_thing_said() {
        let store = Store::open_in_memory().expect("in-memory store");
        store
            .append_messages(&[
                said("1", "#ircx", MessageKind::Privmsg, 0, "first"),
                said("2", "#ircx", MessageKind::Action, 1, "waves"),
                said("3", "#ircx", MessageKind::Join, 2, ""),
                said("4", "#quiet", MessageKind::Join, 3, ""),
            ])
            .unwrap();

        let lines = store
            .last_lines(&[
                ("libera".into(), "#IRCX".into()),
                ("libera".into(), "#quiet".into()),
                ("libera".into(), "#nowhere".into()),
            ])
            .unwrap();

        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].id, "2");
        assert_eq!(lines[0].text, "waves");
    }

    /// Whoever reads the bytes of the file is who a deletion is meant to keep
    /// out, so these look there rather than ask the store.
    #[test]
    fn a_deleted_message_leaves_nothing_in_the_file() {
        type Delete = fn(&Store);
        let ways: [(&str, Delete); 3] = [
            ("conversation", |store| {
                store.delete_target("libera", "sable").unwrap()
            }),
            ("network", |store| {
                store.delete_network_archive("libera").unwrap()
            }),
            ("everything", |store| store.delete_everything().unwrap()),
        ];
        for (what, delete) in ways {
            let directory = tempfile::tempdir().unwrap();
            let path = directory.path().join("archive.db");
            let store = Store::open_without_keyring(&path).unwrap();
            let mut kept = said("kept", "#ircx", MessageKind::Privmsg, 0, "marmalade");
            kept.network = "oftc".into();
            store.append_messages(&[kept]).unwrap();
            for (id, at) in [("1", 1), ("2", 2), ("3", 3)] {
                store
                    .append_messages(&[said(
                        id,
                        "sable",
                        MessageKind::Privmsg,
                        at,
                        "xylophones here",
                    )])
                    .unwrap();
            }
            store
                .set_draft("libera", "sable", "xylophones again")
                .unwrap();
            assert!(in_the_files(directory.path(), "xylophones"), "{what}");

            delete(&store);

            // With the archive still open, as it is when somebody deletes.
            assert!(!in_the_files(directory.path(), "xylophones"), "{what}");
            let found = |query: &str| {
                store
                    .search(&ircx_ipc::SearchRequest {
                        query: query.into(),
                        network: None,
                        target: None,
                        sender: None,
                        after: None,
                        limit: 10,
                    })
                    .unwrap()
                    .len()
            };
            assert_eq!(found("xylophones"), 0, "{what}");
            let left = usize::from(what != "everything");
            assert_eq!(found("marmalade"), left, "{what}");
            assert_eq!(found("rmala"), left, "{what}");
        }
    }

    fn in_the_files(directory: &std::path::Path, word: &str) -> bool {
        std::fs::read_dir(directory).unwrap().any(|entry| {
            std::fs::read(entry.unwrap().path())
                .unwrap()
                .windows(word.len())
                .any(|bytes| bytes == word.as_bytes())
        })
    }
}
