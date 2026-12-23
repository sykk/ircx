//! SQLite persistence: message archive with FTS5, drafts, network config, and
//! credentials held in the OS keyring.

mod credentials;
mod error;
mod message;
mod migrations;

mod archive;
mod call_keys;
mod drafts;
mod networks;
mod search;
mod settings;

pub use call_keys::KnownKey;
pub use error::{in_words, StoreError};

use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use ircx_ipc::{
    CallSettings, ChatMessage, HistoryRequest, NetworkConfig, NetworkId, SaslConfig, SearchHit,
    SearchRequest, TargetName, TransferSettings, TurnServer,
};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::de::DeserializeOwned;
use serde::Serialize;

use credentials::{CredentialStore, MemoryCredentials, OsKeyring};

/// A network-wide retention rule is stored as a target override with no target.
const DEFAULT_TARGET: &str = "";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StsPolicy {
    pub port: Option<u16>,
    pub expires_at: i64,
}

/// One SQLite database, reached by more than one connection so that reading it
/// and changing it are not the same queue.
pub struct Store {
    write: Mutex<Connection>,
    /// `None` for an in-memory archive.
    read: Option<Mutex<Connection>>,
    /// Where to open a connection for a read that walks everything.
    path: Option<std::path::PathBuf>,
    credentials: Box<dyn CredentialStore>,
}

/// A connection for a read that walks everything: its own where the archive is
/// a file, the shared reader where it is in memory.
enum Walking<'a> {
    Own(Connection),
    Shared(MutexGuard<'a, Connection>),
}

impl std::ops::Deref for Walking<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        match self {
            Self::Own(conn) => conn,
            Self::Shared(conn) => conn,
        }
    }
}

/// What the archive weighs, for a screen that would otherwise ask somebody to
/// trust a retention setting they cannot see the effect of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArchiveSize {
    pub messages: u64,
    pub bytes: u64,
}

/// A conversation that was open when the app last ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenTarget {
    Channel(TargetName),
    Query(TargetName),
}

impl OpenTarget {
    pub fn name(&self) -> &str {
        match self {
            Self::Channel(name) | Self::Query(name) => name,
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            Self::Channel(_) => "channel",
            Self::Query(_) => "query",
        }
    }
}

impl Store {
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        Self::open_with(path, Box::new(OsKeyring))
    }

    /// An archive on disk whose credentials go to a process-local map instead
    /// of the OS keyring.
    pub fn open_without_keyring(path: &Path) -> Result<Self, StoreError> {
        Self::open_with(path, Box::new(MemoryCredentials::default()))
    }

    fn open_with(path: &Path, credentials: Box<dyn CredentialStore>) -> Result<Self, StoreError> {
        let opened = |source| StoreError::Open {
            path: path.to_path_buf(),
            source,
        };
        let conn = Connection::open(path).map_err(opened)?;
        let mut store = Self::init(conn, credentials)?;
        // After `init`, so the reader opens onto a schema the migrations have
        // already finished with.
        let read = Self::prepared(Connection::open(path).map_err(opened)?)?;
        store.read = Some(Mutex::new(read));
        store.path = Some(path.to_path_buf());
        Ok(store)
    }

    /// Ephemeral in every respect: passwords go to a process-local map instead
    /// of the OS keyring, so tests never write to the developer's login store.
    pub fn open_in_memory() -> Result<Self, StoreError> {
        let conn = Connection::open_in_memory().map_err(|source| StoreError::Open {
            path: ":memory:".into(),
            source,
        })?;
        Self::init(conn, Box::new(MemoryCredentials::default()))
    }

    /// What every connection to the archive is set up with.
    fn prepared(conn: Connection) -> Result<Connection, StoreError> {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;",
        )?;
        Ok(conn)
    }

    fn init(conn: Connection, credentials: Box<dyn CredentialStore>) -> Result<Self, StoreError> {
        let mut conn = Self::prepared(conn)?;
        migrations::migrate(&mut conn)?;
        Ok(Self {
            write: Mutex::new(conn),
            read: None,
            path: None,
            credentials,
        })
    }

    /// A panic elsewhere leaves the connection usable: rusqlite rolls an open
    /// transaction back when its guard drops, so the poison flag is noise here.
    fn writing(&self) -> MutexGuard<'_, Connection> {
        self.write.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A read short enough that sharing one connection with the other short
    /// reads costs nothing.
    fn reading(&self) -> MutexGuard<'_, Connection> {
        match &self.read {
            Some(read) => read.lock().unwrap_or_else(PoisonError::into_inner),
            None => self.writing(),
        }
    }

    /// A read that walks the whole archive, on a connection nothing else is
    /// waiting for.
    fn walking(&self) -> Walking<'_> {
        match self.path.as_deref().map(Connection::open) {
            Some(Ok(conn)) => match Self::prepared(conn) {
                Ok(conn) => Walking::Own(conn),
                Err(_) => Walking::Shared(self.reading()),
            },
            _ => Walking::Shared(self.reading()),
        }
    }
}

pub(crate) fn to_json<T: Serialize>(value: &T) -> Result<String, StoreError> {
    Ok(serde_json::to_string(value)?)
}

pub(crate) fn from_json_column<T: DeserializeOwned>(
    row: &Row,
    index: usize,
) -> Result<T, StoreError> {
    let raw: String = row.get(index)?;
    Ok(serde_json::from_str(&raw)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ircx_ipc::{SaslConfig, SaslMechanism};

    /// `/setname` writes back to a row nobody edited, so the rest of it has to
    /// survive the write.
    #[test]
    fn setting_the_realname_leaves_the_rest_of_the_network_alone() {
        let store = Store::open_in_memory().unwrap();
        let id = store
            .save_network(&NetworkConfig {
                id: None,
                name: "Libera".into(),
                host: "irc.libera.chat".into(),
                port: 6697,
                tls: true,
                tls_verify: true,
                socks5_proxy: None,
                nick: "sykk".into(),
                alt_nicks: vec!["sykk_".into()],
                username: "sykk".into(),
                realname: "sykk".into(),
                sasl: None,
                connect_commands: vec![],
                autojoin: vec!["#ircx".into()],
                auto_connect: true,
                client_certificate: None,
                quit_message: None,
                part_message: None,
                away_message: None,
            })
            .unwrap();

        store.set_network_realname(&id, "Sykk, of ircx").unwrap();

        let saved = store.list_networks().unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].realname, "Sykk, of ircx");
        assert_eq!(saved[0].nick, "sykk");
        assert_eq!(saved[0].autojoin, vec!["#ircx".to_string()]);
    }

    /// A desktop with no secret service.
    struct NoKeyring;

    impl NoKeyring {
        fn missing<T>() -> Result<T, StoreError> {
            Err(StoreError::Keyring(keyring::Error::NoStorageAccess(
                "no secret service".into(),
            )))
        }
    }

    impl CredentialStore for NoKeyring {
        fn get(&self, _: &str) -> Result<Option<String>, StoreError> {
            Self::missing()
        }
        fn set(&self, _: &str, _: &str) -> Result<(), StoreError> {
            Self::missing()
        }
        fn delete(&self, _: &str) -> Result<(), StoreError> {
            Self::missing()
        }
    }

    #[test]
    fn choosing_a_microphone_needs_no_keyring() {
        let conn = Connection::open_in_memory().unwrap();
        let store = Store::init(conn, Box::new(NoKeyring)).unwrap();
        let settings = CallSettings {
            input: Some("alsa:pipewire".into()),
            ..CallSettings::default()
        };
        store.save_call_settings(&settings).unwrap();
        assert_eq!(store.call_settings().unwrap(), settings);

        // A password that cannot be kept leaves the settings as they were.
        let relayed = CallSettings {
            turn: Some(ircx_ipc::TurnServer {
                url: "turn:turn.example.org".into(),
                username: "sykk".into(),
                password: Some("hunter2".into()),
            }),
            ..CallSettings::default()
        };
        assert!(store.save_call_settings(&relayed).is_err());
        assert_eq!(store.call_settings().unwrap(), settings);
    }

    #[test]
    fn call_settings_keep_the_turn_password_in_the_keyring() {
        let store = Store::open_in_memory().unwrap();
        assert_eq!(store.call_settings().unwrap(), CallSettings::default());

        let turn = |password: Option<&str>| TurnServer {
            url: "turns:turn.example.org:5349".into(),
            username: "sykk".into(),
            password: password.map(Into::into),
        };
        let mut settings = CallSettings {
            stun: Some("stun:stun.example.org".into()),
            turn: Some(turn(Some("hunter2"))),
            relay_only: true,
            input: Some("alsa:pipewire".into()),
            output: None,
            camera: Some("0".into()),
            sounds: false,
        };
        store.save_call_settings(&settings).unwrap();

        let read = store.call_settings().unwrap();
        assert_eq!(read.turn, Some(turn(None)));
        assert!(read.relay_only);
        assert_eq!(read.input.as_deref(), Some("alsa:pipewire"));
        assert_eq!(read.output, None);
        assert_eq!(read.camera.as_deref(), Some("0"));
        assert!(!read.sounds);
        assert_eq!(store.turn_password().unwrap().as_deref(), Some("hunter2"));
        let in_sqlite: i64 = store
            .reading()
            .query_row(
                "SELECT count(*) FROM call_settings WHERE turn_username LIKE '%hunter2%'
                 OR turn_url LIKE '%hunter2%'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(in_sqlite, 0);

        // Saving what was read back, with no password, keeps the one kept.
        store.save_call_settings(&read).unwrap();
        assert_eq!(store.turn_password().unwrap().as_deref(), Some("hunter2"));

        settings.turn = None;
        settings.relay_only = false;
        store.save_call_settings(&settings).unwrap();
        assert_eq!(store.turn_password().unwrap(), None);
    }

    #[test]
    fn a_password_never_lands_in_sqlite() {
        let store = Store::open_in_memory().unwrap();
        store
            .save_network(&NetworkConfig {
                id: None,
                name: "Libera".into(),
                host: "irc.libera.chat".into(),
                port: 6697,
                tls: true,
                tls_verify: true,
                socks5_proxy: None,
                nick: "sykk".into(),
                alt_nicks: vec!["sykk_".into()],
                username: "sykk".into(),
                realname: "sykk".into(),
                sasl: Some(SaslConfig {
                    mechanism: SaslMechanism::Plain,
                    account: "sykk".into(),
                    password: Some("hunter2".into()),
                }),
                connect_commands: vec![],
                autojoin: vec!["#ircx".into()],
                auto_connect: true,
                client_certificate: None,
                quit_message: None,
                part_message: None,
                away_message: None,
            })
            .unwrap();

        let conn = store.writing();
        let mut stmt = conn.prepare("SELECT * FROM networks").unwrap();
        let columns = stmt.column_count();
        let mut rows = stmt.query([]).unwrap();
        let mut inspected = 0;
        while let Some(row) = rows.next().unwrap() {
            for index in 0..columns {
                let value: rusqlite::types::Value = row.get(index).unwrap();
                assert_ne!(
                    value,
                    rusqlite::types::Value::Text("hunter2".into()),
                    "column {index} holds the SASL password"
                );
                inspected += 1;
            }
        }
        assert!(inspected > 0);
    }

    #[test]
    fn watched_nicks_survive_reloads_and_remove_caselessly() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("archive.sqlite3");
        Store::open_without_keyring(&path)
            .unwrap()
            .set_watched_nick("libera", "Sable", true)
            .unwrap();
        let store = Store::open_without_keyring(&path).unwrap();

        assert_eq!(store.watched_nicks("libera").unwrap(), vec!["Sable"]);

        store.set_watched_nick("libera", "sable", false).unwrap();
        assert!(store.watched_nicks("libera").unwrap().is_empty());
    }
}
