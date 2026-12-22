//! Searching the archive, and the bookmarks a search can lead to.

use super::*;

impl Store {
    /// `req.query` is text a person typed, not an FTS5 expression.
    pub fn search(&self, req: &SearchRequest) -> Result<Vec<SearchHit>, StoreError> {
        let terms: Vec<&str> = req.query.split_whitespace().collect();
        if terms.is_empty() {
            return Ok(Vec::new());
        }

        let whole_words = self.matching("messages_fts", &fts_phrases(&terms), req)?;
        if !whole_words.is_empty() {
            return Ok(whole_words);
        }

        // Below three characters there is no trigram to look up, so an emoji or
        // a one-character word in a script that has them is unindexable by
        // either table and the text itself is the only place left to look.
        if terms.iter().all(|term| term.chars().count() >= TRIGRAM_MIN) {
            self.matching("messages_substr", &fts_phrases(&terms), req)
        } else {
            self.scanning(&terms, req)
        }
    }

    pub fn set_bookmark(
        &self,
        network: &str,
        target: &str,
        message_id: &str,
        active: bool,
    ) -> Result<bool, StoreError> {
        let conn = self.writing();
        let found: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM messages
             WHERE network = ?1 AND target = ?2 COLLATE NOCASE AND message_id = ?3)",
            params![network, target, message_id],
            |row| row.get(0),
        )?;
        if !found {
            return Ok(false);
        }
        if active {
            conn.execute(
                "INSERT OR IGNORE INTO bookmarks(message)
                 SELECT id FROM messages
                 WHERE network = ?1 AND target = ?2 COLLATE NOCASE AND message_id = ?3",
                params![network, target, message_id],
            )?;
        } else {
            conn.execute(
                "DELETE FROM bookmarks WHERE message IN (
                     SELECT id FROM messages
                     WHERE network = ?1 AND target = ?2 COLLATE NOCASE AND message_id = ?3
                 )",
                params![network, target, message_id],
            )?;
        }
        Ok(true)
    }

    pub fn bookmarks(
        &self,
        network: Option<&str>,
        target: Option<&str>,
        limit: u32,
    ) -> Result<Vec<SearchHit>, StoreError> {
        let sql = format!(
            "SELECT {columns}, m.text, b.note FROM bookmarks b
             JOIN messages m ON m.id = b.message
             WHERE (?1 IS NULL OR m.network = ?1)
               AND (?2 IS NULL OR m.target = ?2 COLLATE NOCASE)
             ORDER BY m.timestamp DESC, m.id DESC LIMIT ?3",
            columns = message::COLUMNS,
        );
        let conn = self.reading();
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(params![network, target, limit])?;
        let mut messages = Vec::new();
        let mut snippets = Vec::new();
        let mut notes = Vec::new();
        while let Some(row) = rows.next()? {
            messages.push(message::from_row(row)?);
            snippets.push(row.get(message::COLUMN_COUNT)?);
            notes.push(row.get::<_, String>(message::COLUMN_COUNT + 1)?);
        }
        message::attach_reactions(&conn, &mut messages)?;
        Ok(messages
            .into_iter()
            .zip(snippets)
            .zip(notes)
            .map(|((message, snippet), note)| SearchHit {
                message,
                snippet,
                note: (!note.is_empty()).then_some(note),
            })
            .collect())
    }

    pub fn set_bookmark_note(
        &self,
        network: &str,
        target: &str,
        message_id: &str,
        note: &str,
    ) -> Result<bool, StoreError> {
        let changed = self.writing().execute(
            "UPDATE bookmarks SET note = ?4 WHERE message IN (
                 SELECT id FROM messages
                 WHERE network = ?1 AND target = ?2 COLLATE NOCASE AND message_id = ?3
             )",
            params![network, target, message_id, note],
        )?;
        Ok(changed > 0)
    }

    /// One of the two FTS tables, asked the same question.
    pub(super) fn matching(
        &self,
        index: &str,
        query: &str,
        req: &SearchRequest,
    ) -> Result<Vec<SearchHit>, StoreError> {
        let sql = format!(
            "SELECT {columns}, snippet({index}, 0, '<mark>', '</mark>', '…', 12)
             FROM {index}
             JOIN messages m ON m.id = {index}.rowid
             WHERE {index} MATCH ?1
               AND (?2 IS NULL OR m.network = ?2)
               AND (?3 IS NULL OR m.target = ?3 COLLATE NOCASE)
               AND (?4 IS NULL OR m.sender_nick = ?4 COLLATE NOCASE)
               AND (?5 IS NULL OR m.timestamp >= ?5)
             ORDER BY m.timestamp DESC, m.id DESC
             LIMIT ?6",
            columns = message::COLUMNS,
        );

        let conn = self.reading();
        let mut stmt = conn.prepare(&sql).map_err(search_error)?;
        let mut rows = stmt
            .query(params![
                query,
                req.network,
                req.target,
                req.sender,
                req.after,
                req.limit
            ])
            .map_err(search_error)?;
        let mut found = Vec::new();
        let mut snippets: Vec<String> = Vec::new();
        while let Some(row) = rows.next().map_err(search_error)? {
            found.push(message::from_row(row)?);
            snippets.push(row.get(message::COLUMN_COUNT)?);
        }
        message::attach_reactions(&conn, &mut found)?;

        Ok(found
            .into_iter()
            .zip(snippets)
            .map(|(message, snippet)| SearchHit {
                message,
                snippet,
                note: None,
            })
            .collect())
    }

    /// What is left when no index can help: read the text and look.
    pub(super) fn scanning(
        &self,
        terms: &[&str],
        req: &SearchRequest,
    ) -> Result<Vec<SearchHit>, StoreError> {
        // Every term has to appear, which is what the FTS paths mean by ANDing
        // their phrases.
        let conditions = (0..terms.len())
            .map(|index| format!("m.text LIKE '%' || ?{} || '%' ESCAPE '\\'", index + 6))
            .collect::<Vec<_>>()
            .join(" AND ");
        let sql = format!(
            "SELECT {columns} FROM messages m
             WHERE (?1 IS NULL OR m.network = ?1)
               AND (?2 IS NULL OR m.target = ?2)
               AND (?3 IS NULL OR m.sender_nick = ?3 COLLATE NOCASE)
               AND (?4 IS NULL OR m.timestamp >= ?4)
               AND {conditions}
             ORDER BY m.timestamp DESC, m.id DESC
             LIMIT ?5",
            columns = message::COLUMNS,
        );

        let conn = self.reading();
        let mut stmt = conn.prepare(&sql)?;
        let mut bound: Vec<&dyn rusqlite::ToSql> = vec![
            &req.network,
            &req.target,
            &req.sender,
            &req.after,
            &req.limit,
        ];
        let escaped: Vec<String> = terms.iter().map(|term| like_literal(term)).collect();
        bound.extend(escaped.iter().map(|term| term as &dyn rusqlite::ToSql));

        let mut rows = stmt.query(bound.as_slice())?;
        let mut found = Vec::new();
        while let Some(row) = rows.next()? {
            found.push(message::from_row(row)?);
        }
        message::attach_reactions(&conn, &mut found)?;

        Ok(found
            .into_iter()
            .map(|message| {
                let snippet = around_match(&message.text, terms[0]);
                SearchHit {
                    message,
                    snippet,
                    note: None,
                }
            })
            .collect())
    }
}

/// The shortest query the trigram index can answer.
const TRIGRAM_MIN: usize = 3;

/// Turns what the user typed into an FTS5 expression that means it literally.
fn fts_phrases(terms: &[&str]) -> String {
    terms
        .iter()
        .map(|term| format!("\"{}\"", term.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(" ")
}

/// A term as a LIKE operand rather than a pattern: `%`, `_` and the escape
/// character itself are what the user typed, not wildcards.
fn like_literal(term: &str) -> String {
    let mut escaped = String::with_capacity(term.len());
    for character in term.chars() {
        if matches!(character, '%' | '_' | '\\') {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

/// How much of a message travels either side of the hit, in characters.
const SNIPPET_REACH: usize = 24;

/// A snippet for the scanning path, shaped like the one `snippet()` returns.
fn around_match(text: &str, term: &str) -> String {
    let characters: Vec<char> = text.chars().collect();
    let needle: Vec<char> = term.chars().collect();
    let found = characters.windows(needle.len()).position(|window| {
        window
            .iter()
            .zip(&needle)
            .all(|(here, wanted)| here.eq_ignore_ascii_case(wanted))
    });
    let Some(start) = found else {
        return characters.iter().take(SNIPPET_REACH * 2).collect();
    };
    let end = start + needle.len();

    let before = start.saturating_sub(SNIPPET_REACH);
    let after = (end + SNIPPET_REACH).min(characters.len());
    let slice = |from: usize, to: usize| characters[from..to].iter().collect::<String>();

    format!(
        "{}{}<mark>{}</mark>{}{}",
        if before > 0 { "…" } else { "" },
        slice(before, start),
        slice(start, end),
        slice(end, after),
        if after < characters.len() { "…" } else { "" },
    )
}

/// SQLite reports a malformed FTS5 query as a plain error whose message names
/// `fts5`.
fn search_error(err: rusqlite::Error) -> StoreError {
    let message = err.to_string();
    if message.contains("fts5:") {
        StoreError::Search(message)
    } else {
        StoreError::Sqlite(err)
    }
}
