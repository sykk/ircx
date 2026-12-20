//! Settings: the upload provider, mutes, ignores, MONITOR, highlights, transfers, the tray and the idle timer.

use super::*;

impl Store {
    /// The configured upload provider, or `None` when there is not one — which
    /// the spec names as a configuration rather than a failure.
    ///
    /// The token is never read back, for the reason the SASL password is not:
    /// a value that only travels one way cannot be leaked by a screen that
    /// shows what is stored. Whether there is one is read back, because a
    /// screen that cannot ask that has to guess, and a provider saved without
    /// its secret is a provider that fails at the upload.
    pub fn upload_provider(&self) -> Result<Option<UploadProvider>, StoreError> {
        let conn = self.reading();
        let mut stmt = conn.prepare(
            "SELECT endpoint, method, auth_header, s3_region, s3_access_key_id, form
             FROM upload_provider WHERE only = 0",
        )?;
        let mut rows = stmt.query([])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        // Both columns or neither: a half-configured signer would sign with a
        // region nobody chose.
        let region: Option<String> = row.get(3)?;
        let access_key_id: Option<String> = row.get(4)?;
        let form: Option<String> = row.get(5)?;
        Ok(Some(UploadProvider {
            endpoint: row.get(0)?,
            method: serde_json::from_str(&row.get::<_, String>(1)?)?,
            auth_header: row.get(2)?,
            token: None,
            token_saved: self.upload_token()?.is_some(),
            s3: region
                .zip(access_key_id)
                .map(|(region, access_key_id)| S3Credentials {
                    region,
                    access_key_id,
                }),
            form: form.map(|form| serde_json::from_str(&form)).transpose()?,
        }))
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

    /// The token the provider is called with, read at the moment of an upload
    /// rather than held anywhere it could be shown.
    pub fn upload_token(&self) -> Result<Option<String>, StoreError> {
        self.credentials.get(credentials::UPLOAD_PROVIDER)
    }

    /// Replaces the provider. A `token` of `None` leaves whatever is stored
    /// alone; an empty token clears it when the provider needs no credential.
    pub fn save_upload_provider(&self, provider: &UploadProvider) -> Result<(), StoreError> {
        match provider.token.as_deref() {
            Some(token) if !token.is_empty() => {
                self.credentials.set(credentials::UPLOAD_PROVIDER, token)?;
            }
            Some("")
                if provider.s3.is_none()
                    && provider.auth_header.as_deref().is_none_or(str::is_empty) =>
            {
                self.credentials.delete(credentials::UPLOAD_PROVIDER)?;
            }
            _ => {}
        }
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
                to_json(&provider.method)?,
                provider.auth_header,
                provider.s3.as_ref().map(|s3| &s3.region),
                provider.s3.as_ref().map(|s3| &s3.access_key_id),
                provider.form.as_ref().map(to_json).transpose()?,
            ],
        )?;
        Ok(())
    }

    /// Forgets the provider and its token together. Leaving the token behind
    /// would keep a credential for something the user said they no longer use.
    pub fn remove_upload_provider(&self) -> Result<(), StoreError> {
        self.writing().execute("DELETE FROM upload_provider", [])?;
        self.credentials.delete(credentials::UPLOAD_PROVIDER)
    }

    /// Mutes a conversation, or the whole network when `target` is `None`.
    ///
    /// A row is the whole state, so unmuting deletes rather than writing a
    /// false. Nothing else is stored against the key and a table of rows saying
    /// "not muted" would be a second way to say what absence already says.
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
    /// string among them being the network itself. What a session holds, so it
    /// can answer per message without going to disk.
    pub fn muted_targets(&self, network: &str) -> Result<Vec<String>, StoreError> {
        let conn = self.reading();
        let mut statement = conn.prepare("SELECT target FROM muted WHERE network = ?1")?;
        let targets = statement
            .query_map(params![network], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(targets)
    }

    /// Everything muted, on every network, with the network named.
    ///
    /// The name travels with the id because the settings window has no network
    /// list to look one up in — it runs no event bridge — and a page listing
    /// hashes is a page nobody can act on. Ordered so the list does not move
    /// under somebody halfway down it.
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
    ///
    /// A mute follows a rename the way a draft does. The alternative fails in
    /// the direction that interrupts you: a bot muted for its build output
    /// renames itself and starts being loud again, for a reason nobody watching
    /// the sidebar could work out.
    pub fn move_muted(&self, network: &str, from: &str, to: &str) -> Result<(), StoreError> {
        self.writing().execute(
            "UPDATE OR REPLACE muted SET target = ?3
             WHERE network = ?1 AND target = ?2 COLLATE NOCASE",
            params![network, from, to],
        )?;
        Ok(())
    }

    /// Starts or stops ignoring somebody on one network.
    ///
    /// A row is the whole state, the way a mute is: absence says "not
    /// ignored" and there is nothing to store beside the key.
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

    /// Who is ignored on one network. What a session holds, so it can answer
    /// per message without going to disk.
    pub fn ignored_nicks(&self, network: &str) -> Result<Vec<String>, StoreError> {
        let conn = self.reading();
        let mut statement = conn.prepare("SELECT nick FROM ignored WHERE network = ?1")?;
        let nicks = statement
            .query_map(params![network], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(nicks)
    }

    /// Everybody ignored, on every network, with the network named. The name
    /// travels with the id for the reason `muted_conversations` explains.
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
    ///
    /// Insertion order rather than alphabetical: this is a list somebody typed,
    /// and a page that reorders it under them on every save is one they cannot
    /// keep their place in.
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

    /// `None` where nothing has been changed, which is the ordinary case: the
    /// defaults include a download directory only the application layer can
    /// name, so an unwritten row is left for it to fill in rather than being
    /// invented here.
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

    /// Whether closing the window hides it rather than ending the session.
    ///
    /// No row means nobody has chosen, and the answer then is to hide: a client
    /// left running is what a status icon is for. Whether there is an icon to
    /// hide to is the shell's question, not this one's.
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
    ///
    /// No row means nobody has chosen, and the answer then is never. An away
    /// status the reader did not ask for is this client telling a channel
    /// something about them that they never said.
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
