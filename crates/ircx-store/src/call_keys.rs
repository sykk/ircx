//! Call keys: this machine's identity, and the keys other people presented.

use super::*;

/// The key someone last presented on a network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownKey {
    pub key: Vec<u8>,
    /// The reader compared a code for this key.
    pub verified: bool,
}

impl Store {
    /// This machine's identity seed, as it was saved.
    pub fn call_identity(&self) -> Result<Option<String>, StoreError> {
        self.credentials.get(credentials::CALL_IDENTITY)
    }

    pub fn save_call_identity(&self, seed: &str) -> Result<(), StoreError> {
        self.credentials.set(credentials::CALL_IDENTITY, seed)
    }

    pub fn call_key(&self, network: &str, nick: &str) -> Result<Option<KnownKey>, StoreError> {
        let known = self
            .reading()
            .query_row(
                "SELECT key, verified FROM call_keys WHERE network = ?1 AND nick = ?2",
                params![network, nick],
                |row| {
                    Ok(KnownKey {
                        key: row.get(0)?,
                        verified: row.get::<_, i64>(1)? != 0,
                    })
                },
            )
            .optional()?;
        Ok(known)
    }

    /// Every key presented on one network, by the nick that presented it.
    pub fn call_keys(&self, network: &str) -> Result<Vec<(String, KnownKey)>, StoreError> {
        let conn = self.reading();
        let mut statement =
            conn.prepare("SELECT nick, key, verified FROM call_keys WHERE network = ?1")?;
        let rows = statement
            .query_map(params![network], |row| {
                let key = KnownKey {
                    key: row.get(1)?,
                    verified: row.get::<_, i64>(2)? != 0,
                };
                Ok((row.get(0)?, key))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Records the key someone presented. A verified key is kept until the
    /// reader compares a code for the new one: a different key from a
    /// verified person is a warning, not a replacement.
    pub fn remember_call_key(
        &self,
        network: &str,
        nick: &str,
        key: &[u8],
    ) -> Result<(), StoreError> {
        self.writing().execute(
            "INSERT INTO call_keys (network, nick, key, verified) VALUES (?1, ?2, ?3, 0)
             ON CONFLICT (network, nick) DO UPDATE SET key = excluded.key, nick = excluded.nick
             WHERE verified = 0",
            params![network, nick, key],
        )?;
        Ok(())
    }

    /// The reader compared a code for `key`, which replaces any other.
    pub fn verify_call_key(&self, network: &str, nick: &str, key: &[u8]) -> Result<(), StoreError> {
        self.writing().execute(
            "INSERT INTO call_keys (network, nick, key, verified) VALUES (?1, ?2, ?3, 1)
             ON CONFLICT (network, nick) DO UPDATE SET
                 key = excluded.key, nick = excluded.nick, verified = 1",
            params![network, nick, key],
        )?;
        Ok(())
    }

    pub fn forget_call_key(&self, network: &str, nick: &str) -> Result<(), StoreError> {
        self.writing().execute(
            "DELETE FROM call_keys WHERE network = ?1 AND nick = ?2",
            params![network, nick],
        )?;
        Ok(())
    }

    /// Everybody verified, on every network, with the network named.
    pub fn verified_people(&self) -> Result<Vec<(String, String, String)>, StoreError> {
        let conn = self.reading();
        let mut statement = conn.prepare(
            "SELECT k.network, COALESCE(n.name, k.network), k.nick
             FROM call_keys k LEFT JOIN networks n ON n.id = k.network
             WHERE k.verified = 1
             ORDER BY COALESCE(n.name, k.network), k.nick",
        )?;
        let rows = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Store {
        Store::open_in_memory().unwrap()
    }

    #[test]
    fn the_identity_seed_goes_to_the_keyring() {
        let store = store();
        assert_eq!(store.call_identity().unwrap(), None);
        store.save_call_identity("c2VlZA==").unwrap();
        assert_eq!(store.call_identity().unwrap().as_deref(), Some("c2VlZA=="));
    }

    #[test]
    fn an_unverified_key_follows_whatever_was_presented_last() {
        let store = store();
        store.remember_call_key("libera", "Sable", b"one").unwrap();
        store.remember_call_key("libera", "sable", b"two").unwrap();
        let known = store.call_key("libera", "SABLE").unwrap().unwrap();
        assert_eq!(known.key, b"two");
        assert!(!known.verified);
        assert!(store.call_key("oftc", "sable").unwrap().is_none());
    }

    #[test]
    fn a_verified_key_is_kept_when_another_is_presented() {
        let store = store();
        store.verify_call_key("libera", "sable", b"one").unwrap();
        store.remember_call_key("libera", "sable", b"two").unwrap();
        let known = store.call_key("libera", "sable").unwrap().unwrap();
        assert_eq!(known.key, b"one");
        assert!(known.verified);

        store.verify_call_key("libera", "sable", b"two").unwrap();
        assert_eq!(
            store.call_key("libera", "sable").unwrap().unwrap().key,
            b"two"
        );
    }

    #[test]
    fn only_verified_people_are_listed_and_forgetting_removes_them() {
        let store = store();
        store.verify_call_key("libera", "sable", b"one").unwrap();
        store.remember_call_key("libera", "wren", b"two").unwrap();
        assert_eq!(
            store.verified_people().unwrap(),
            vec![("libera".into(), "libera".into(), "sable".into())]
        );
        assert_eq!(store.call_keys("libera").unwrap().len(), 2);
        assert!(store.call_keys("oftc").unwrap().is_empty());
        store.forget_call_key("libera", "Sable").unwrap();
        assert!(store.verified_people().unwrap().is_empty());
    }
}
