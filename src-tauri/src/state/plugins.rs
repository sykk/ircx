//! The plugin library: listing, installing, grants and removal, and telling the networks when it changes.

use super::*;

/// Plugins' secret settings, kept in the keyring through the store: the same
/// place a network's password is kept, under entries of their own.
pub fn plugin_secrets(store: Arc<Store>) -> ircx_core::SecretStore {
    struct Keyring(Arc<Store>);
    impl ircx_core::Secrets for Keyring {
        fn get(&self, plugin: &str, key: &str) -> Result<Option<String>, String> {
            self.0
                .plugin_secret(plugin, key)
                .map_err(|error| error.to_string())
        }
        fn set(&self, plugin: &str, key: &str, value: &str) -> Result<(), String> {
            self.0
                .set_plugin_secret(plugin, key, value)
                .map_err(|error| error.to_string())
        }
        fn delete(&self, plugin: &str, key: &str) -> Result<(), String> {
            self.0
                .delete_plugin_secret(plugin, key)
                .map_err(|error| error.to_string())
        }
    }
    Arc::new(Keyring(store))
}

impl App {
    /// Every installed plugin, with what it asks for beside what it was given.
    pub fn list_plugins(&self) -> Result<Vec<InstalledPlugin>, String> {
        Ok(self
            .plugin_runtime()?
            .installed()
            .iter()
            .map(describe_plugin)
            .collect())
    }

    /// The buttons the composer draws, from every plugin granted
    /// `add-actions`. Drawing them starts no plugin.
    pub fn plugin_actions(&self) -> Result<Vec<ComposerAction>, String> {
        Ok(self
            .plugin_runtime()?
            .actions()
            .iter()
            .map(ircx_core::describe_action)
            .collect())
    }

    /// Copies a plugin folder into the library. It arrives granted nothing;
    /// what the user allows is a separate decision and a separate call.
    pub async fn install_plugin(&self, source: &Path) -> Result<InstalledPlugin, String> {
        let installed = self
            .plugin_runtime()?
            .install(source)
            .map_err(describe_library)?;
        self.plugin_changed(installed.id()).await;
        Ok(describe_plugin(&installed))
    }

    /// Writes exactly what it is given, so granting less is how a permission is
    /// taken back and granting nothing turns the plugin off.
    pub async fn set_plugin_grants(
        &self,
        plugin: &str,
        grants: PluginGrants,
    ) -> Result<InstalledPlugin, String> {
        let installed = self
            .plugin_runtime()?
            .set_grants(plugin, chosen_grants(grants))
            .map_err(describe_library)?;
        self.plugin_changed(plugin).await;
        Ok(describe_plugin(&installed))
    }

    /// Keeps what the user entered in one of a plugin's settings, or clears it
    /// when `value` is `None`. A secret goes to the keyring and comes back as
    /// set, never as itself.
    pub async fn set_plugin_setting(
        &self,
        plugin: &str,
        key: &str,
        value: Option<String>,
    ) -> Result<InstalledPlugin, String> {
        let runtime = self.plugin_runtime()?;
        let installed = runtime
            .set_setting(plugin, key, value.as_deref())
            .map_err(describe_library)?;
        Ok(describe_plugin(&installed))
    }

    pub async fn remove_plugin(&self, plugin: &str) -> Result<(), String> {
        self.plugin_runtime()?
            .remove(plugin)
            .map_err(describe_library)?;
        self.plugin_changed(plugin).await;
        Ok(())
    }

    /// Tells every running network that this plugin's library entry changed, so
    /// a hook it dropped is asked again.
    ///
    /// The strikes belong to a connection and nothing else clears them, so
    /// without this a plugin repaired and installed again stays switched off
    /// until the client restarts — which is the repair nobody tries first.
    ///
    /// Every network rather than the ones the plugin reaches: which channels it
    /// is granted is part of what may just have changed.
    pub(super) async fn plugin_changed(&self, plugin: &str) {
        // Collected before the awaits, because `guard` is a std lock and the
        // sends are not instant.
        let senders: Vec<_> = self.guard().values().map(NetworkHandle::commands).collect();
        for sender in senders {
            let changed = SessionCommand::PluginChanged {
                plugin: plugin.to_owned(),
            };
            // Bounded so one wedged network cannot hold the news back from
            // every network after it in the map.
            match timeout(REPLY_TIMEOUT, sender.send(changed)).await {
                Ok(Ok(())) => {}
                Ok(Err(_)) => {
                    warn!(%plugin, "a network stopped before it could be told the plugin changed");
                }
                Err(_) => {
                    warn!(%plugin, "a network was too busy to be told the plugin changed");
                }
            }
        }
    }

    pub(super) fn plugin_runtime(&self) -> Result<&PluginRuntime, String> {
        self.plugins.as_deref().ok_or_else(|| {
            "Your plugins folder could not be opened, so plugins are off until ircx is restarted"
                .to_string()
        })
    }
}
