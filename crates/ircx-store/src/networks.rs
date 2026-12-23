//! Configured networks, their STS policies, the conversations to reopen, channel keys and the SASL password.

use super::*;

impl Store {
    pub fn list_networks(&self) -> Result<Vec<NetworkConfig>, StoreError> {
        let conn = self.reading();
        let mut stmt = conn.prepare(&format!(
            "SELECT {NETWORK_COLUMNS} FROM networks ORDER BY name"
        ))?;
        let mut rows = stmt.query([])?;
        let mut networks = Vec::new();
        while let Some(row) = rows.next()? {
            networks.push(network_from_row(row)?);
        }
        Ok(networks)
    }

    pub fn sts_policy(&self, host: &str, now: i64) -> Result<Option<StsPolicy>, StoreError> {
        self.reading()
            .query_row(
                "SELECT port, expires_at FROM sts_policy
                 WHERE host = ?1 AND expires_at > ?2",
                params![host, now],
                |row| {
                    Ok(StsPolicy {
                        port: row.get(0)?,
                        expires_at: row.get(1)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn save_sts_policy(
        &self,
        host: &str,
        port: Option<u16>,
        expires_at: i64,
    ) -> Result<(), StoreError> {
        self.writing().execute(
            "INSERT INTO sts_policy (host, port, expires_at) VALUES (?1, ?2, ?3)
             ON CONFLICT (host) DO UPDATE SET
                 port = excluded.port,
                 expires_at = excluded.expires_at",
            params![host, port, expires_at],
        )?;
        Ok(())
    }

    pub fn delete_sts_policy(&self, host: &str) -> Result<(), StoreError> {
        self.writing()
            .execute("DELETE FROM sts_policy WHERE host = ?1", [host])?;
        Ok(())
    }

    /// What `/setname` changed, so the next launch registers with it.
    pub fn set_network_realname(&self, network: &str, realname: &str) -> Result<(), StoreError> {
        self.writing().execute(
            "UPDATE networks SET realname = ?2 WHERE id = ?1",
            params![network, realname],
        )?;
        Ok(())
    }

    /// The SASL password goes to the keyring and never to SQLite.
    pub fn save_network(&self, config: &NetworkConfig) -> Result<NetworkId, StoreError> {
        let id = match &config.id {
            Some(id) => id.clone(),
            None => self
                .writing()
                .query_row("SELECT lower(hex(randomblob(16)))", [], |row| row.get(0))?,
        };

        match config.sasl.as_ref() {
            Some(sasl) => {
                if let Some(password) = sasl.password.as_deref().filter(|p| !p.is_empty()) {
                    self.credentials.set(&id, password)?;
                }
            }
            None => self.credentials.delete(&id)?,
        }

        let mechanism = config
            .sasl
            .as_ref()
            .map(|sasl| to_json(&sasl.mechanism))
            .transpose()?;
        let account = config.sasl.as_ref().map(|sasl| sasl.account.clone());

        self.writing().execute(
            &format!(
                "INSERT INTO networks ({NETWORK_COLUMNS})
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16,
                         ?17, ?18, ?19, ?20)
                 ON CONFLICT (id) DO UPDATE SET
                     name = excluded.name,
                     host = excluded.host,
                     port = excluded.port,
                     tls = excluded.tls,
                     tls_verify = excluded.tls_verify,
                     nick = excluded.nick,
                     alt_nicks = excluded.alt_nicks,
                     username = excluded.username,
                     realname = excluded.realname,
                     sasl_mechanism = excluded.sasl_mechanism,
                     sasl_account = excluded.sasl_account,
                     connect_commands = excluded.connect_commands,
                     autojoin = excluded.autojoin,
                     auto_connect = excluded.auto_connect,
                     client_certificate = excluded.client_certificate,
                     socks5_proxy = excluded.socks5_proxy,
                     quit_message = excluded.quit_message,
                     part_message = excluded.part_message,
                     away_message = excluded.away_message"
            ),
            params![
                id,
                config.name,
                config.host,
                config.port,
                config.tls,
                config.tls_verify,
                config.nick,
                to_json(&config.alt_nicks)?,
                config.username,
                config.realname,
                mechanism,
                account,
                to_json(&config.connect_commands)?,
                to_json(&config.autojoin)?,
                config.auto_connect,
                config.client_certificate,
                config.socks5_proxy,
                config.quit_message,
                config.part_message,
                config.away_message,
            ],
        )?;

        Ok(id)
    }

    /// Drops the config, its password and the conversations it had open.
    pub fn remove_network(&self, id: &NetworkId) -> Result<(), StoreError> {
        self.credentials.delete(id)?;
        // Before the rows that name them: a keyring entry whose row is gone is
        // one nothing can find again.
        for (channel, _) in self.channel_keys(id)? {
            self.credentials
                .delete(&credentials::channel_key(id, &channel))?;
        }
        let mut conn = self.writing();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM networks WHERE id = ?1", params![id])?;
        tx.execute("DELETE FROM open_targets WHERE network = ?1", params![id])?;
        tx.execute("DELETE FROM drafts WHERE network = ?1", params![id])?;
        tx.execute("DELETE FROM channel_keys WHERE network = ?1", params![id])?;
        // Retention is a setting, and "forgets its settings" is what the screen
        // says.
        tx.execute("DELETE FROM retention WHERE network = ?1", params![id])?;
        // Mute is a setting too, and a conversation muted on a network that is
        // gone is one nobody can find to unmute.
        tx.execute("DELETE FROM muted WHERE network = ?1", params![id])?;
        // And an ignore, for the same reason: a nick means nothing without the
        // network it was said on.
        tx.execute("DELETE FROM ignored WHERE network = ?1", params![id])?;
        tx.execute("DELETE FROM watched_nicks WHERE network = ?1", params![id])?;
        tx.execute("DELETE FROM call_keys WHERE network = ?1", params![id])?;
        tx.commit()?;
        Ok(())
    }

    /// Records a conversation as open, so the next launch comes back to it.
    pub fn remember_target(&self, network: &str, target: &OpenTarget) -> Result<(), StoreError> {
        self.writing().execute(
            "INSERT INTO open_targets (network, target, kind) VALUES (?1, ?2, ?3)
             ON CONFLICT (network, target) DO UPDATE SET kind = excluded.kind",
            params![network, target.name(), target.kind()],
        )?;
        Ok(())
    }

    /// Drops a conversation from the set the next launch reopens.
    pub fn forget_target(&self, network: &str, target: &str) -> Result<(), StoreError> {
        self.writing().execute(
            "DELETE FROM open_targets WHERE network = ?1 AND target = ?2",
            params![network, target],
        )?;
        Ok(())
    }

    pub fn open_targets(&self, network: &str) -> Result<Vec<OpenTarget>, StoreError> {
        let conn = self.reading();
        let mut stmt = conn
            .prepare("SELECT target, kind FROM open_targets WHERE network = ?1 ORDER BY target")?;
        let mut rows = stmt.query(params![network])?;
        let mut targets = Vec::new();
        while let Some(row) = rows.next()? {
            let name: TargetName = row.get(0)?;
            let kind: String = row.get(1)?;
            targets.push(match kind.as_str() {
                "channel" => OpenTarget::Channel(name),
                _ => OpenTarget::Query(name),
            });
        }
        Ok(targets)
    }

    /// Remembers the key a channel is joined with, or forgets it.
    pub fn set_channel_key(
        &self,
        network: &NetworkId,
        channel: &str,
        key: Option<&str>,
    ) -> Result<(), StoreError> {
        let channel = channel.to_lowercase();
        let entry = credentials::channel_key(network, &channel);
        match key.filter(|key| !key.is_empty()) {
            Some(key) => {
                // Write the index first.
                self.writing().execute(
                    "INSERT OR IGNORE INTO channel_keys (network, channel) VALUES (?1, ?2)",
                    params![network, channel],
                )?;
                self.credentials.set(&entry, key)?;
            }
            None => {
                self.credentials.delete(&entry)?;
                self.writing().execute(
                    "DELETE FROM channel_keys WHERE network = ?1 AND channel = ?2",
                    params![network, channel],
                )?;
            }
        }
        Ok(())
    }

    /// Every channel on this network that has a key, with it.
    pub fn channel_keys(&self, network: &NetworkId) -> Result<Vec<(String, String)>, StoreError> {
        let conn = self.reading();
        let mut statement =
            conn.prepare("SELECT channel FROM channel_keys WHERE network = ?1 ORDER BY channel")?;
        let channels = statement
            .query_map(params![network], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut held = Vec::new();
        for channel in channels {
            if let Some(key) = self
                .credentials
                .get(&credentials::channel_key(network, &channel))?
            {
                held.push((channel, key));
            }
        }
        Ok(held)
    }

    pub fn sasl_password(&self, network: &NetworkId) -> Result<Option<String>, StoreError> {
        self.credentials.get(network)
    }
}

const NETWORK_COLUMNS: &str = "id, name, host, port, tls, tls_verify, nick, alt_nicks, username, \
     realname, sasl_mechanism, sasl_account, connect_commands, autojoin, auto_connect, \
     client_certificate, socks5_proxy, quit_message, part_message, away_message";

fn network_from_row(row: &Row) -> Result<NetworkConfig, StoreError> {
    let mechanism: Option<String> = row.get(10)?;
    let account: Option<String> = row.get(11)?;
    let sasl = match (mechanism, account) {
        (Some(mechanism), Some(account)) => Some(SaslConfig {
            mechanism: serde_json::from_str(&mechanism)?,
            account,
            password: None,
        }),
        _ => None,
    };

    Ok(NetworkConfig {
        id: Some(row.get(0)?),
        name: row.get(1)?,
        host: row.get(2)?,
        port: row.get(3)?,
        tls: row.get(4)?,
        tls_verify: row.get(5)?,
        nick: row.get(6)?,
        alt_nicks: from_json_column(row, 7)?,
        username: row.get(8)?,
        realname: row.get(9)?,
        sasl,
        connect_commands: from_json_column(row, 12)?,
        autojoin: from_json_column(row, 13)?,
        auto_connect: row.get(14)?,
        client_certificate: row.get(15)?,
        socks5_proxy: row.get(16)?,
        quit_message: row.get(17)?,
        part_message: row.get(18)?,
        away_message: row.get(19)?,
    })
}
