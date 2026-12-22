//! Settings: the old upload provider, mutes, ignores, MONITOR, highlights, transfers, calls, the tray and the idle timer.

use super::*;

impl Store {
    /// The upload provider an earlier ircx kept, with its token, for moving
    /// into the Uploads plugin's settings.
    pub fn legacy_upload_provider(&self) -> Result<Option<LegacyUploadProvider>, StoreError> {
        let row = {
            let conn = self.reading();
            let mut stmt = conn.prepare(
                "SELECT endpoint, method, auth_header, s3_region, s3_access_key_id, form
                 FROM upload_provider WHERE only = 0",
            )?;
            let mut rows = stmt.query([])?;
            let Some(row) = rows.next()? else {
                return Ok(None);
            };
            let method: String = row.get(1)?;
            let region: Option<String> = row.get(3)?;
            let access_key_id: Option<String> = row.get(4)?;
            let form: Option<String> = row.get(5)?;
            LegacyUploadProvider {
                endpoint: row.get(0)?,
                post: serde_json::from_str::<String>(&method)? == "POST",
                auth_header: row.get(2)?,
                token: None,
                // Both columns or neither: a half-configured signer would
                // sign with a region nobody chose.
                s3: region.zip(access_key_id),
                form: form.map(|form| serde_json::from_str(&form)).transpose()?,
            }
        };
        Ok(Some(LegacyUploadProvider {
            token: self.credentials.get(credentials::UPLOAD_PROVIDER)?,
            ..row
        }))
    }

    /// Writes a provider the way an earlier ircx did, for the tests of the move
    /// into the Uploads plugin.
    #[doc(hidden)]
    pub fn save_legacy_upload_provider(
        &self,
        provider: &LegacyUploadProvider,
    ) -> Result<(), StoreError> {
        if let Some(token) = provider.token.as_deref() {
            self.credentials.set(credentials::UPLOAD_PROVIDER, token)?;
        }
        let method = if provider.post { "POST" } else { "PUT" };
        self.writing().execute(
            "INSERT INTO upload_provider
                 (only, endpoint, method, auth_header, s3_region, s3_access_key_id, form)
             VALUES (0, ?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (only) DO UPDATE SET
                 endpoint = excluded.endpoint,
                 method = excluded.method,
                 auth_header = excluded.auth_header,
                 s3_region = excluded.s3_region,
                 s3_access_key_id = excluded.s3_access_key_id,
                 form = excluded.form",
            params![
                provider.endpoint,
                to_json(&method)?,
                provider.auth_header,
                provider.s3.as_ref().map(|(region, _)| region),
                provider.s3.as_ref().map(|(_, key)| key),
                provider.form.as_ref().map(to_json).transpose()?,
            ],
        )?;
        Ok(())
    }

    /// One of a plugin's secret settings, read from the keyring when the
    /// plugin asks for it and handed to nobody else.
    pub fn plugin_secret(&self, plugin: &str, key: &str) -> Result<Option<String>, StoreError> {
        self.credentials
            .get(&credentials::plugin_secret(plugin, key))
    }

    pub fn set_plugin_secret(
        &self,
        plugin: &str,
        key: &str,
        value: &str,
    ) -> Result<(), StoreError> {
        self.credentials
            .set(&credentials::plugin_secret(plugin, key), value)
    }

    pub fn delete_plugin_secret(&self, plugin: &str, key: &str) -> Result<(), StoreError> {
        self.credentials
            .delete(&credentials::plugin_secret(plugin, key))
    }

    /// Forgets the old provider and its token together, once they have moved.
    pub fn forget_legacy_upload_provider(&self) -> Result<(), StoreError> {
        self.writing().execute("DELETE FROM upload_provider", [])?;
        self.credentials.delete(credentials::UPLOAD_PROVIDER)
    }

    /// Mutes a conversation, or the whole network when `target` is `None`.
    pub fn set_muted(
        &self,
        network: &str,
        target: Option<&str>,
        muted: bool,
    ) -> Result<(), StoreError> {
        let target = target.unwrap_or(DEFAULT_TARGET);
        let conn = self.writing();
        if muted {
            conn.execute(
                "INSERT OR IGNORE INTO muted (network, target) VALUES (?1, ?2)",
                params![network, target],
            )?;
        } else {
            conn.execute(
                "DELETE FROM muted WHERE network = ?1 AND target = ?2 COLLATE NOCASE",
                params![network, target],
            )?;
        }
        Ok(())
    }

    /// What is muted on one network, as the targets themselves — an empty
    /// string among them being the network itself.
    pub fn muted_targets(&self, network: &str) -> Result<Vec<String>, StoreError> {
        let conn = self.reading();
        let mut statement = conn.prepare("SELECT target FROM muted WHERE network = ?1")?;
        let targets = statement
            .query_map(params![network], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(targets)
    }

    /// Everything muted, on every network, with the network named.
    pub fn muted_conversations(&self) -> Result<Vec<(String, String, String)>, StoreError> {
        let conn = self.reading();
        let mut statement = conn.prepare(
            "SELECT m.network, COALESCE(n.name, m.network), m.target
             FROM muted m LEFT JOIN networks n ON n.id = m.network
             ORDER BY COALESCE(n.name, m.network), m.target",
        )?;
        let rows = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Moves a mute to the nick a query was renamed to.
    pub fn move_muted(&self, network: &str, from: &str, to: &str) -> Result<(), StoreError> {
        self.writing().execute(
            "UPDATE OR REPLACE muted SET target = ?3
             WHERE network = ?1 AND target = ?2 COLLATE NOCASE",
            params![network, from, to],
        )?;
        Ok(())
    }

    /// Starts or stops ignoring somebody on one network.
    pub fn set_ignored(&self, network: &str, nick: &str, ignored: bool) -> Result<(), StoreError> {
        let conn = self.writing();
        if ignored {
            conn.execute(
                "INSERT OR IGNORE INTO ignored (network, nick) VALUES (?1, ?2)",
                params![network, nick],
            )?;
        } else {
            conn.execute(
                "DELETE FROM ignored WHERE network = ?1 AND nick = ?2 COLLATE NOCASE",
                params![network, nick],
            )?;
        }
        Ok(())
    }

    /// Who is ignored on one network.
    pub fn ignored_nicks(&self, network: &str) -> Result<Vec<String>, StoreError> {
        let conn = self.reading();
        let mut statement = conn.prepare("SELECT nick FROM ignored WHERE network = ?1")?;
        let nicks = statement
            .query_map(params![network], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(nicks)
    }

    /// Everybody ignored, on every network, with the network named.
    pub fn ignored_people(&self) -> Result<Vec<(String, String, String)>, StoreError> {
        let conn = self.reading();
        let mut statement = conn.prepare(
            "SELECT i.network, COALESCE(n.name, i.network), i.nick
             FROM ignored i LEFT JOIN networks n ON n.id = i.network
             ORDER BY COALESCE(n.name, i.network), i.nick",
        )?;
        let rows = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn set_watched_nick(
        &self,
        network: &str,
        nick: &str,
        watched: bool,
    ) -> Result<(), StoreError> {
        let conn = self.writing();
        if watched {
            conn.execute(
                "INSERT OR IGNORE INTO watched_nicks (network, nick) VALUES (?1, ?2)",
                params![network, nick],
            )?;
        } else {
            conn.execute(
                "DELETE FROM watched_nicks WHERE network = ?1 AND nick = ?2 COLLATE NOCASE",
                params![network, nick],
            )?;
        }
        Ok(())
    }

    pub fn watched_nicks(&self, network: &str) -> Result<Vec<String>, StoreError> {
        let conn = self.reading();
        let mut statement =
            conn.prepare("SELECT nick FROM watched_nicks WHERE network = ?1 ORDER BY nick")?;
        let nicks = statement
            .query_map(params![network], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(nicks)
    }

    pub fn watched_people(&self) -> Result<Vec<(String, String, String)>, StoreError> {
        let conn = self.reading();
        let mut statement = conn.prepare(
            "SELECT w.network, COALESCE(n.name, w.network), w.nick
             FROM watched_nicks w LEFT JOIN networks n ON n.id = w.network
             ORDER BY COALESCE(n.name, w.network), w.nick",
        )?;
        let rows = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// The words that raise a conversation beside the reader's nickname, in the
    /// order they were last written.
    pub fn highlight_words(&self) -> Result<Vec<String>, StoreError> {
        let conn = self.reading();
        let mut statement = conn.prepare("SELECT word FROM highlight_word ORDER BY rowid")?;
        let words = statement
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(words)
    }

    /// Replaces the list wholesale, which is how the page edits it: a word has
    /// no identity beyond itself, so an addition and a removal are the same
    /// write.
    pub fn set_highlight_words(&self, words: &[String]) -> Result<(), StoreError> {
        let mut conn = self.writing();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM highlight_word", [])?;
        for word in words {
            // Two spellings of one word collide on the caseless key, and the
            // one typed first is the one kept.
            tx.execute(
                "INSERT OR IGNORE INTO highlight_word (word) VALUES (?1)",
                params![word],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The names whose lines never interrupt the reader, in the order they were
    /// last written — `highlight_words` says why the order is that one.
    pub fn hushed_nicks(&self) -> Result<Vec<String>, StoreError> {
        let conn = self.reading();
        let mut statement = conn.prepare("SELECT nick FROM hushed_nick ORDER BY rowid")?;
        let nicks = statement
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(nicks)
    }

    /// Replaces the list wholesale, as `set_highlight_words` does and for the
    /// same reason: a name has no identity beyond itself.
    pub fn set_hushed_nicks(&self, nicks: &[String]) -> Result<(), StoreError> {
        let mut conn = self.writing();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM hushed_nick", [])?;
        for nick in nicks {
            tx.execute(
                "INSERT OR IGNORE INTO hushed_nick (nick) VALUES (?1)",
                params![nick],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// `None` where nothing has been changed, which is the ordinary case.
    pub fn transfer_settings(&self) -> Result<Option<TransferSettings>, StoreError> {
        let conn = self.reading();
        let settings = conn
            .query_row(
                "SELECT directory, first_port, last_port, address, passive
                 FROM transfer_settings WHERE only = 0",
                [],
                |row| {
                    let first: Option<u16> = row.get(1)?;
                    let last: Option<u16> = row.get(2)?;
                    Ok(TransferSettings {
                        directory: row.get(0)?,
                        ports: first.zip(last),
                        address: row.get(3)?,
                        passive: row.get::<_, i64>(4)? != 0,
                    })
                },
            )
            .optional()?;
        Ok(settings)
    }

    pub fn save_transfer_settings(&self, settings: &TransferSettings) -> Result<(), StoreError> {
        let (first, last) = match settings.ports {
            Some((first, last)) => (Some(first), Some(last)),
            None => (None, None),
        };
        self.writing().execute(
            "INSERT INTO transfer_settings (only, directory, first_port, last_port, address, passive)
             VALUES (0, ?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (only) DO UPDATE SET
                 directory = excluded.directory,
                 first_port = excluded.first_port,
                 last_port = excluded.last_port,
                 address = excluded.address,
                 passive = excluded.passive",
            params![
                settings.directory,
                first,
                last,
                settings.address,
                settings.passive as i64
            ],
        )?;
        Ok(())
    }

    /// Every field empty where nothing has been changed, which is the
    /// ordinary case: no STUN, no TURN, nothing relayed.
    pub fn call_settings(&self) -> Result<CallSettings, StoreError> {
        let row = self
            .reading()
            .query_row(
                "SELECT stun, turn_url, turn_username, relay_only, input, output, camera
                 FROM call_settings WHERE only = 0",
                [],
                |row| {
                    let url: Option<String> = row.get(1)?;
                    let username: Option<String> = row.get(2)?;
                    Ok(CallSettings {
                        stun: row.get(0)?,
                        turn: url.map(|url| TurnServer {
                            url,
                            username: username.unwrap_or_default(),
                            password: None,
                        }),
                        relay_only: row.get::<_, i64>(3)? != 0,
                        input: row.get(4)?,
                        output: row.get(5)?,
                        camera: row.get(6)?,
                    })
                },
            )
            .optional()?;
        Ok(row.unwrap_or_default())
    }

    /// The TURN password, for the call that needs it and nobody else.
    pub fn turn_password(&self) -> Result<Option<String>, StoreError> {
        self.credentials.get(credentials::TURN_PASSWORD)
    }

    /// A password of `None` keeps the one already kept, as SASL does; taking
    /// the TURN server away forgets it.
    pub fn save_call_settings(&self, settings: &CallSettings) -> Result<(), StoreError> {
        let turn = settings.turn.as_ref();
        self.writing().execute(
            "INSERT INTO call_settings
                 (only, stun, turn_url, turn_username, relay_only, input, output, camera)
             VALUES (0, ?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (only) DO UPDATE SET
                 stun = excluded.stun,
                 turn_url = excluded.turn_url,
                 turn_username = excluded.turn_username,
                 relay_only = excluded.relay_only,
                 input = excluded.input,
                 output = excluded.output,
                 camera = excluded.camera",
            params![
                settings.stun,
                turn.map(|turn| &turn.url),
                turn.map(|turn| &turn.username),
                settings.relay_only as i64,
                settings.input,
                settings.output,
                settings.camera
            ],
        )?;
        match turn {
            None => self.credentials.delete(credentials::TURN_PASSWORD),
            Some(TurnServer {
                password: Some(password),
                ..
            }) => self.credentials.set(credentials::TURN_PASSWORD, password),
            Some(_) => Ok(()),
        }
    }

    /// Whether closing the window hides it rather than ending the session.
    pub fn close_to_tray(&self) -> Result<bool, StoreError> {
        let chosen: Option<i64> = self
            .reading()
            .query_row(
                "SELECT close_to_tray FROM tray_settings WHERE only = 0",
                [],
                |row| row.get(0),
            )
            .optional()?;
        Ok(chosen != Some(0))
    }

    pub fn set_close_to_tray(&self, hide: bool) -> Result<(), StoreError> {
        self.writing().execute(
            "INSERT INTO tray_settings (only, close_to_tray) VALUES (0, ?1)
             ON CONFLICT (only) DO UPDATE SET close_to_tray = excluded.close_to_tray",
            params![hide as i64],
        )?;
        Ok(())
    }

    /// After how many idle minutes to say the reader is away, or `None` for
    /// never.
    pub fn away_after(&self) -> Result<Option<u32>, StoreError> {
        let chosen: Option<i64> = self
            .reading()
            .query_row(
                "SELECT idle_minutes FROM away_settings WHERE only = 0",
                [],
                |row| row.get(0),
            )
            .optional()?;
        Ok(chosen
            .filter(|minutes| *minutes > 0)
            .and_then(|minutes| u32::try_from(minutes).ok()))
    }

    pub fn set_away_after(&self, minutes: Option<u32>) -> Result<(), StoreError> {
        self.writing().execute(
            "INSERT INTO away_settings (only, idle_minutes) VALUES (0, ?1)
             ON CONFLICT (only) DO UPDATE SET idle_minutes = excluded.idle_minutes",
            params![i64::from(minutes.unwrap_or(0))],
        )?;
        Ok(())
    }
}

/// The upload provider an earlier ircx kept in its own settings, before
/// uploads became a plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyUploadProvider {
    pub endpoint: String,
    /// `POST` rather than `PUT`, for a provider that takes the file as the
    /// request body.
    pub post: bool,
    pub auth_header: Option<String>,
    /// The token, or the S3 secret access key when `s3` is set: it was the
    /// provider's one secret either way.
    pub token: Option<String>,
    /// Region and access key id, for S3-compatible storage.
    pub s3: Option<(String, String)>,
    pub form: Option<LegacyForm>,
}

/// A form upload, as it was kept.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyForm {
    pub file_field: String,
    pub fields: Vec<(String, String)>,
}
