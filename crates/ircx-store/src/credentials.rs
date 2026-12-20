use std::collections::HashMap;
use std::sync::Mutex;

use crate::StoreError;

const SERVICE: &str = "ircx";

/// Where the upload provider's token is kept.
///
/// The same store as a network's SASL password, under a name no network can
/// take: an id is 32 hex characters, so nothing generated can equal this.
pub(crate) const UPLOAD_PROVIDER: &str = "upload-provider";

/// Where a channel's key is kept, under a name no network can take for the
/// reason `UPLOAD_PROVIDER` cannot be taken: an id is 32 hex characters, and
/// this carries a colon.
///
/// The channel is lowercased rather than folded by the network's casemapping,
/// which this layer does not know. Two channels differing only in the case of
/// `[`, `]`, `\` or `~` would share an entry under rfc1459 rules; they are the
/// same channel on most networks and nowhere near common enough to carry the
/// casemapping down here for.
pub(crate) fn channel_key(network: &str, channel: &str) -> String {
    format!("channel-key:{network}:{}", channel.to_lowercase())
}

/// Where one of a plugin's secret settings is kept. A plugin id and a setting
/// key are both lowercase letters, digits and hyphens, so the colons keep two
/// plugins' entries apart and nothing generated for a network can equal one.
pub(crate) fn plugin_secret(plugin: &str, key: &str) -> String {
    format!("plugin-secret:{plugin}:{key}")
}

/// The seam that keeps tests off the developer's real keyring.
pub(crate) trait CredentialStore: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<String>, StoreError>;
    fn set(&self, key: &str, password: &str) -> Result<(), StoreError>;
    fn delete(&self, key: &str) -> Result<(), StoreError>;
}

pub(crate) struct OsKeyring;

impl OsKeyring {
    fn entry(key: &str) -> Result<keyring::Entry, StoreError> {
        keyring::Entry::new(SERVICE, key).map_err(StoreError::Keyring)
    }
}

impl CredentialStore for OsKeyring {
    fn get(&self, key: &str) -> Result<Option<String>, StoreError> {
        match Self::entry(key)?.get_password() {
            Ok(password) => Ok(Some(password)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(source) => Err(StoreError::Keyring(source)),
        }
    }

    fn set(&self, key: &str, password: &str) -> Result<(), StoreError> {
        Self::entry(key)?
            .set_password(password)
            .map_err(StoreError::Keyring)
    }

    fn delete(&self, key: &str) -> Result<(), StoreError> {
        match Self::entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(source) => Err(StoreError::Keyring(source)),
        }
    }
}

#[derive(Default)]
pub(crate) struct MemoryCredentials(Mutex<HashMap<String, String>>);

impl MemoryCredentials {
    fn map(&self) -> std::sync::MutexGuard<'_, HashMap<String, String>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl CredentialStore for MemoryCredentials {
    fn get(&self, key: &str) -> Result<Option<String>, StoreError> {
        Ok(self.map().get(key).cloned())
    }

    fn set(&self, key: &str, password: &str) -> Result<(), StoreError> {
        self.map().insert(key.to_owned(), password.to_owned());
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), StoreError> {
        self.map().remove(key);
        Ok(())
    }
}
