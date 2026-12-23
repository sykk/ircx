use rusqlite::Connection;

use crate::StoreError;

const MIGRATIONS: &[&str] = &[
    INITIAL,
    MESSAGE_ID_INDEX,
    OPEN_TARGETS,
    REACTIONS,
    VIA,
    ANNOTATIONS,
    RAISED,
    UPLOAD_PROVIDER,
    UPLOAD_S3,
    WRITTEN_AT,
    SUBSTRING_INDEX,
    CLIENT_CERTIFICATE,
    TIMELINE_NOCASE,
    UPLOAD_FORM,
    HIGHLIGHT_WORDS,
    MUTED,
    STS_POLICY,
    BOOKMARKS,
    IGNORED,
    BOOKMARK_NOTES,
    SOCKS5_PROXY,
    WATCHED_NICKS,
    TRANSFER_SETTINGS,
    DEFAULT_MESSAGES,
    TRAY_SETTINGS,
    HUSHED_NICKS,
    AWAY_SETTINGS,
    REDACTIONS,
    CHANNEL_KEYS,
    CALL_SETTINGS,
    CALL_SOUNDS,
    CALL_KEYS,
];

/// Applies every migration the database has not seen yet.
pub(crate) fn migrate(conn: &mut Connection) -> Result<(), StoreError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_version (
             version    INTEGER PRIMARY KEY,
             applied_at TEXT NOT NULL
         )",
    )?;

    let current: u32 = conn.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM schema_version",
        [],
        |row| row.get(0),
    )?;
    let supported = MIGRATIONS.len() as u32;
    if current > supported {
        return Err(StoreError::SchemaTooNew {
            found: current,
            supported,
        });
    }

    for (index, sql) in MIGRATIONS.iter().enumerate().skip(current as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.execute(
            "INSERT INTO schema_version (version, applied_at)
             VALUES (?1, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))",
            [index as u32 + 1],
        )?;
        tx.commit()?;
    }

    Ok(())
}

const INITIAL: &str = r#"
CREATE TABLE networks (
    id               TEXT PRIMARY KEY,
    name             TEXT NOT NULL,
    host             TEXT NOT NULL,
    port             INTEGER NOT NULL,
    tls              INTEGER NOT NULL,
    tls_verify       INTEGER NOT NULL,
    nick             TEXT NOT NULL,
    alt_nicks        TEXT NOT NULL,
    username         TEXT NOT NULL,
    realname         TEXT NOT NULL,
    sasl_mechanism   TEXT,
    sasl_account     TEXT,
    connect_commands TEXT NOT NULL,
    autojoin         TEXT NOT NULL,
    auto_connect     INTEGER NOT NULL
);

CREATE TABLE messages (
    id                 INTEGER PRIMARY KEY,
    message_id         TEXT NOT NULL,
    server_msgid       TEXT,
    network            TEXT NOT NULL,
    target             TEXT NOT NULL,
    kind               TEXT NOT NULL,
    sender_nick        TEXT NOT NULL,
    sender_user        TEXT,
    sender_host        TEXT,
    sender_account     TEXT,
    sender_is_self     INTEGER NOT NULL,
    timestamp          TEXT NOT NULL,
    timestamp_is_local INTEGER NOT NULL,
    text               TEXT NOT NULL,
    tags               TEXT NOT NULL,
    reply_to           TEXT,
    batch              TEXT,
    delivery           TEXT NOT NULL,
    attachments        TEXT NOT NULL,
    encryption         TEXT NOT NULL,
    raw                TEXT NOT NULL
);

CREATE INDEX idx_messages_timeline ON messages (network, target, timestamp DESC);

CREATE UNIQUE INDEX idx_messages_msgid ON messages (network, server_msgid)
    WHERE server_msgid IS NOT NULL;

-- Replayed history without a msgid can only be recognised by its content.
CREATE UNIQUE INDEX idx_messages_content
    ON messages (network, target, timestamp, sender_nick, text)
    WHERE server_msgid IS NULL;

CREATE VIRTUAL TABLE messages_fts USING fts5 (
    text,
    content = 'messages',
    content_rowid = 'id'
);

CREATE TRIGGER messages_fts_insert AFTER INSERT ON messages BEGIN
    INSERT INTO messages_fts (rowid, text) VALUES (new.id, new.text);
END;

CREATE TRIGGER messages_fts_delete AFTER DELETE ON messages BEGIN
    INSERT INTO messages_fts (messages_fts, rowid, text) VALUES ('delete', old.id, old.text);
END;

CREATE TRIGGER messages_fts_update AFTER UPDATE ON messages BEGIN
    INSERT INTO messages_fts (messages_fts, rowid, text) VALUES ('delete', old.id, old.text);
    INSERT INTO messages_fts (rowid, text) VALUES (new.id, new.text);
END;

CREATE TABLE drafts (
    network TEXT NOT NULL,
    target  TEXT NOT NULL,
    text    TEXT NOT NULL,
    PRIMARY KEY (network, target)
);

-- An empty target is the network-wide default. A sentinel rather than NULL
-- because SQLite lets NULL repeat inside a primary key.
CREATE TABLE retention (
    network TEXT NOT NULL,
    target  TEXT NOT NULL,
    days    INTEGER,
    PRIMARY KEY (network, target)
);
"#;

/// Confirming a delivery reaches its row by the id the message was drawn with,
/// which is the one lookup the timeline index cannot serve.
const MESSAGE_ID_INDEX: &str = r#"
CREATE INDEX idx_messages_message_id ON messages (network, message_id);
"#;

/// The conversations that were open when the app last ran.
const OPEN_TARGETS: &str = r#"
CREATE TABLE open_targets (
    network TEXT NOT NULL,
    target  TEXT NOT NULL,
    kind    TEXT NOT NULL,
    PRIMARY KEY (network, target)
);
"#;

/// Reactions key on the `msgid` the `+reply` tag named, not on a row in
/// `messages`.
const REACTIONS: &str = r#"
CREATE TABLE reactions (
    id      INTEGER PRIMARY KEY,
    network TEXT NOT NULL,
    msgid   TEXT NOT NULL,
    nick    TEXT NOT NULL,
    emoji   TEXT NOT NULL
);

CREATE UNIQUE INDEX idx_reactions_one_each ON reactions (network, msgid, nick, emoji);
"#;

/// The PEM a network presents to authenticate with SASL EXTERNAL.
const CLIENT_CERTIFICATE: &str = r#"
ALTER TABLE networks ADD COLUMN client_certificate TEXT;
"#;

const SOCKS5_PROXY: &str = r#"
ALTER TABLE networks ADD COLUMN socks5_proxy TEXT;
"#;

/// The timeline queries match `target` without case (`load_history` says why),
/// which the BINARY-collated index could not serve.
const TIMELINE_NOCASE: &str = r#"
DROP INDEX idx_messages_timeline;
CREATE INDEX idx_messages_timeline
    ON messages (network, target COLLATE NOCASE, timestamp DESC);
"#;

/// Which plugin produced a message, by its id.
const VIA: &str = r#"
ALTER TABLE messages ADD COLUMN via TEXT;
"#;

/// What a plugin said about a message.
const ANNOTATIONS: &str = r#"
CREATE TABLE annotations (
    network TEXT NOT NULL,
    msgid   TEXT NOT NULL,
    plugin  TEXT NOT NULL,
    text    TEXT NOT NULL,
    PRIMARY KEY (network, msgid, plugin)
);
"#;

/// Where an attachment goes before its link is sent.
const UPLOAD_PROVIDER: &str = r#"
CREATE TABLE upload_provider (
    only        INTEGER PRIMARY KEY CHECK (only = 0),
    endpoint    TEXT NOT NULL,
    method      TEXT NOT NULL,
    auth_header TEXT
);
"#;

/// S3-compatible storage signs the request instead of sending a token, so it
/// needs two more things stored and the same one secret.
const UPLOAD_S3: &str = r#"
ALTER TABLE upload_provider ADD COLUMN s3_region TEXT;
ALTER TABLE upload_provider ADD COLUMN s3_access_key_id TEXT;
"#;

/// A host that takes the file as a form upload rather than as the request body,
/// which is what the hosts asking for no account take.
const UPLOAD_FORM: &str = r#"
ALTER TABLE upload_provider ADD COLUMN form TEXT;
"#;

/// When a message of ours reached the socket, on this machine's clock.
const WRITTEN_AT: &str = r#"
ALTER TABLE messages ADD COLUMN written_at TEXT;
"#;

/// Which messages a notification rule thought worth interrupting the user for,
/// and which rule thought so.
const RAISED: &str = r#"
CREATE TABLE raised (
    network TEXT NOT NULL,
    msgid   TEXT NOT NULL,
    plugin  TEXT NOT NULL,
    PRIMARY KEY (network, msgid, plugin)
);
"#;

/// A second index over the same column, tokenised into overlapping
/// three-character runs, so a search can reach inside a word.
const SUBSTRING_INDEX: &str = r#"
CREATE VIRTUAL TABLE messages_substr USING fts5 (
    text,
    tokenize = 'trigram',
    content = 'messages',
    content_rowid = 'id'
);

INSERT INTO messages_substr (messages_substr) VALUES ('rebuild');

CREATE TRIGGER messages_substr_insert AFTER INSERT ON messages BEGIN
    INSERT INTO messages_substr (rowid, text) VALUES (new.id, new.text);
END;

CREATE TRIGGER messages_substr_delete AFTER DELETE ON messages BEGIN
    INSERT INTO messages_substr (messages_substr, rowid, text) VALUES ('delete', old.id, old.text);
END;

CREATE TRIGGER messages_substr_update AFTER UPDATE ON messages BEGIN
    INSERT INTO messages_substr (messages_substr, rowid, text) VALUES ('delete', old.id, old.text);
    INSERT INTO messages_substr (rowid, text) VALUES (new.id, new.text);
END;
"#;

/// The words that raise a conversation the way the reader's nickname does.
const HIGHLIGHT_WORDS: &str = r#"
CREATE TABLE highlight_word (
    word TEXT PRIMARY KEY COLLATE NOCASE
);
"#;

/// Conversations the reader does not want interrupting them.
const MUTED: &str = r#"
CREATE TABLE muted (
    network TEXT NOT NULL,
    target  TEXT NOT NULL,
    PRIMARY KEY (network, target)
);
"#;

/// People the reader does not want to hear from, per network.
const IGNORED: &str = r#"
CREATE TABLE ignored (
    network TEXT NOT NULL,
    nick    TEXT NOT NULL,
    PRIMARY KEY (network, nick)
);
"#;

/// The names whose lines never interrupt the reader.
const HUSHED_NICKS: &str = r#"
CREATE TABLE hushed_nick (
    nick TEXT PRIMARY KEY COLLATE NOCASE
);
"#;

const STS_POLICY: &str = r#"
CREATE TABLE sts_policy (
    host       TEXT PRIMARY KEY COLLATE NOCASE,
    port       INTEGER,
    expires_at INTEGER NOT NULL
);
"#;

const BOOKMARKS: &str = r#"
CREATE TABLE bookmarks (
    message INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE
);
"#;

const BOOKMARK_NOTES: &str = r#"
ALTER TABLE bookmarks ADD COLUMN note TEXT NOT NULL DEFAULT '';
"#;

const WATCHED_NICKS: &str = r#"
CREATE TABLE watched_nicks (
    network TEXT NOT NULL,
    nick    TEXT NOT NULL,
    PRIMARY KEY (network, nick)
);
"#;

/// Where a file received over DCC lands, and what this client is able to tell
/// the other side about reaching it.
const TRANSFER_SETTINGS: &str = r#"
CREATE TABLE transfer_settings (
    only        INTEGER PRIMARY KEY CHECK (only = 0),
    directory   TEXT NOT NULL,
    first_port  INTEGER,
    last_port   INTEGER,
    address     TEXT,
    passive     INTEGER NOT NULL
);
"#;

/// Null rather than defaulted to a string.
const DEFAULT_MESSAGES: &str = r#"
ALTER TABLE networks ADD COLUMN quit_message TEXT;
ALTER TABLE networks ADD COLUMN part_message TEXT;
ALTER TABLE networks ADD COLUMN away_message TEXT;
"#;

/// One row, like the transfer settings above and for the same reason: none of
/// it is per network.
const TRAY_SETTINGS: &str = r#"
CREATE TABLE tray_settings (
    only          INTEGER PRIMARY KEY CHECK (only = 0),
    close_to_tray INTEGER NOT NULL
);
"#;

/// After how many idle minutes to say you are away.
const AWAY_SETTINGS: &str = r#"
CREATE TABLE away_settings (
    only         INTEGER PRIMARY KEY CHECK (only = 0),
    idle_minutes INTEGER NOT NULL
);
"#;

/// Who withdrew a message, for the ones that were.
const REDACTIONS: &str = r#"
ALTER TABLE messages ADD COLUMN redacted_by TEXT;
"#;

/// Which channels have a key, and nothing about what it is.
const CHANNEL_KEYS: &str = r#"
CREATE TABLE channel_keys (
    network TEXT NOT NULL,
    channel TEXT NOT NULL,
    PRIMARY KEY (network, channel)
);
"#;

/// One row: how calls reach the other side. The TURN password is in the
/// keyring, never here.
const CALL_SETTINGS: &str = r#"
CREATE TABLE call_settings (
    only          INTEGER PRIMARY KEY CHECK (only = 0),
    stun          TEXT,
    turn_url      TEXT,
    turn_username TEXT,
    relay_only    INTEGER NOT NULL,
    input         TEXT,
    output        TEXT,
    camera        TEXT
);
"#;

/// On for everybody, those who had saved the page before it too.
const CALL_SOUNDS: &str = r#"
ALTER TABLE call_settings ADD COLUMN sounds INTEGER NOT NULL DEFAULT 1;
"#;

/// The call key each person last presented, and whether the reader compared a
/// code for it. The keys are public; this machine's own is in the keyring.
const CALL_KEYS: &str = r#"
CREATE TABLE call_keys (
    network  TEXT NOT NULL,
    nick     TEXT NOT NULL COLLATE NOCASE,
    key      BLOB NOT NULL,
    verified INTEGER NOT NULL,
    PRIMARY KEY (network, nick)
);
"#;

#[cfg(test)]
mod tests {
    use super::*;

    /// The caseless target match has to be a seek.
    #[test]
    fn the_timeline_index_serves_the_caseless_match() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn).unwrap();

        let plan: String = conn
            .query_row(
                "EXPLAIN QUERY PLAN
                 SELECT id FROM messages
                  WHERE network = 'n' AND target = '#c' COLLATE NOCASE
                  ORDER BY timestamp DESC LIMIT 50",
                [],
                |row| row.get(3),
            )
            .unwrap();
        assert!(
            plan.contains("idx_messages_timeline") && plan.contains("target=?"),
            "the match should seek the index, not scan the network: {plan}"
        );
    }

    #[test]
    fn applies_once_and_is_idempotent_on_reopen() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        migrate(&mut conn).unwrap();

        let versions: Vec<u32> = conn
            .prepare("SELECT version FROM schema_version ORDER BY version")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(versions, (1..=MIGRATIONS.len() as u32).collect::<Vec<_>>());
    }

    /// The upgrade a user with an existing archive takes.
    #[test]
    fn an_archive_one_version_behind_gains_the_schema_and_keeps_its_rows() {
        let mut conn = Connection::open_in_memory().unwrap();
        for sql in MIGRATIONS.iter().take(MIGRATIONS.len() - 1) {
            conn.execute_batch(sql).unwrap();
        }
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS schema_version (
                 version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL)",
        )
        .unwrap();
        for version in 1..MIGRATIONS.len() as u32 {
            conn.execute(
                "INSERT INTO schema_version (version, applied_at) VALUES (?1, '')",
                [version],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO messages (message_id, network, target, kind, sender_nick,
                                   sender_is_self, timestamp, timestamp_is_local, text,
                                   tags, delivery, attachments, encryption, raw)
             VALUES ('m1','libera','#ircx','privmsg','sable',0,'2026-01-01T00:00:00Z',0,
                     'hello','[]','\"delivered\"','[]','plaintext','')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO bookmarks(message) SELECT id FROM messages WHERE message_id = 'm1'",
            [],
        )
        .unwrap();

        migrate(&mut conn).unwrap();

        let held: u32 = conn
            .query_row("SELECT COUNT(*) FROM messages", [], |row| row.get(0))
            .unwrap();
        assert_eq!(held, 1, "the upgrade keeps what was already archived");
        let note: String = conn
            .query_row("SELECT note FROM bookmarks", [], |row| row.get(0))
            .unwrap();
        assert_eq!(note, "");
        // Whatever the last migration added, reached through the row that was
        // already there.
        let indexed: u32 = conn
            .query_row(
                "SELECT COUNT(*) FROM messages_substr WHERE messages_substr MATCH '\"ell\"'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            indexed, 1,
            "the rebuild reaches history older than the index"
        );
    }

    /// #401.
    #[test]
    fn a_network_configured_before_the_column_keeps_its_settings() {
        let mut conn = Connection::open_in_memory().unwrap();
        for sql in MIGRATIONS.iter().take(MIGRATIONS.len() - 1) {
            conn.execute_batch(sql).unwrap();
        }
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS schema_version (
                 version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL)",
        )
        .unwrap();
        for version in 1..MIGRATIONS.len() as u32 {
            conn.execute(
                "INSERT INTO schema_version (version, applied_at) VALUES (?1, '')",
                [version],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO networks (id, name, host, port, tls, tls_verify, nick, alt_nicks,
                                   username, realname, connect_commands, autojoin, auto_connect)
             VALUES ('n1','Libera','irc.libera.chat',6697,1,1,'sable','[]','sable','Sable',
                     '[]','[]',1)",
            [],
        )
        .unwrap();

        migrate(&mut conn).unwrap();

        let (nick, certificate, proxy): (String, Option<String>, Option<String>) = conn
            .query_row(
                "SELECT nick, client_certificate, socks5_proxy FROM networks WHERE id = 'n1'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(nick, "sable");
        assert_eq!(certificate, None);
        assert_eq!(proxy, None);
    }

    #[test]
    fn refuses_a_database_from_the_future() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        conn.execute(
            "INSERT INTO schema_version (version, applied_at) VALUES (99, '')",
            [],
        )
        .unwrap();

        let err = migrate(&mut conn).unwrap_err();
        assert!(matches!(err, StoreError::SchemaTooNew { found: 99, .. }));
    }
}
