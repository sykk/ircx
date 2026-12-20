//! Installed plugins on disk.
//!
//! ```text
//! <root>/<id>/plugin.json   what the author declared
//! <root>/<id>/<entry>.wasm  the code: a WebAssembly component
//! <root>/<id>/grants.json   what the user allowed, written only from here
//! <root>/<id>/data.json     the plugin's own storage, if it was granted any
//! <root>/<id>/settings.json what the user entered in its settings, secrets aside
//! ```
//!
//! Installing copies those first two files and nothing else, so a plugin
//! cannot arrive with its own grants already written.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::manifest::{Grants, Manifest, ManifestError};
use crate::settings::{self, SettingError};

const MANIFEST_FILE: &str = "plugin.json";
const GRANTS_FILE: &str = "grants.json";
const DATA_FILE: &str = "data.json";
/// What the user entered in the plugin's settings, secrets aside. Written by
/// the host only: the plugin's own writing goes to `data.json`.
const SETTINGS_FILE: &str = "settings.json";
/// Beside the plugins' folders rather than in one: which plugins ircx put
/// there itself, and the manifest it put there. See
/// [`Library::offer_bundled`].
const BUNDLED_FILE: &str = "bundled.json";
/// A plugin is a small program: a Rust one with its standard library is a few
/// hundred kilobytes. Anything this large is a mistake or an attempt to make
/// loading expensive, because the whole of it is compiled when it loads.
const MAX_SOURCE_BYTES: u64 = 8 << 20;
/// The first eight bytes of a WebAssembly component: the magic number, then
/// the component layer's version. A core module has a different version, and
/// would install and then fail at every call.
const COMPONENT_HEADER: [u8; 8] = [0x00, 0x61, 0x73, 0x6d, 0x0d, 0x00, 0x01, 0x00];

#[derive(Debug, Clone)]
pub struct Installed {
    pub manifest: Manifest,
    /// What the user allowed. Empty until they say otherwise: installing a
    /// plugin grants it nothing.
    pub grants: Grants,
    pub directory: PathBuf,
    /// What the user entered in the settings the manifest declares, secrets
    /// aside: those are in the keyring. A key missing here has its default.
    pub values: BTreeMap<String, String>,
    /// Which secret settings hold something in the keyring. Kept here, names
    /// only, so listing the plugins never has to ask the keyring — which can
    /// put an unlock prompt on screen at launch for nothing.
    pub secrets_set: BTreeSet<String>,
}

impl Installed {
    pub fn id(&self) -> &str {
        &self.manifest.id
    }

    /// A JavaScript plugin from before the move to WebAssembly. It is listed,
    /// its grants and data are kept, and it never runs.
    pub fn needs_update(&self) -> bool {
        self.manifest.needs_update()
    }

    pub(crate) fn entry(&self) -> PathBuf {
        self.directory.join(&self.manifest.entry)
    }

    pub(crate) fn data_file(&self) -> PathBuf {
        self.directory.join(DATA_FILE)
    }
}

/// What [`Library::offer_bundled`] did.
#[derive(Debug)]
pub enum Offered {
    /// Installed for the first time, granted nothing.
    Installed(Installed),
    /// Replaced the version ircx installed earlier, keeping its grants.
    Updated(Installed),
    /// Already the version offered.
    Current,
    /// The user removed it, and it stays removed.
    Declined,
    /// A plugin of the user's holds the id, or they replaced ircx's.
    Theirs,
}

/// The set of installed plugins. Opening one is a directory listing, which is
/// what a launch with no plugins pays.
pub struct Library {
    root: PathBuf,
    plugins: BTreeMap<String, Installed>,
}

impl Library {
    pub fn open(root: PathBuf) -> Result<Self, LibraryError> {
        let mut plugins = BTreeMap::new();
        let entries = match fs::read_dir(&root) {
            Ok(entries) => entries,
            // No directory is the ordinary case for a user with no plugins.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self { root, plugins })
            }
            Err(error) => return Err(LibraryError::Unreadable(error)),
        };

        for entry in entries.flatten() {
            let directory = entry.path();
            if !directory.is_dir() {
                continue;
            }
            match read_installed(&directory) {
                Ok(installed) => {
                    plugins.insert(installed.id().to_owned(), installed);
                }
                // One unreadable plugin directory is not a reason to start
                // with none of them.
                Err(error) => {
                    tracing::warn!(directory = %directory.display(), %error, "ignoring a plugin");
                }
            }
        }
        Ok(Self { root, plugins })
    }

    pub fn installed(&self) -> Vec<Installed> {
        self.plugins.values().cloned().collect()
    }

    pub fn get(&self, id: &str) -> Option<&Installed> {
        self.plugins.get(id)
    }

    /// Copies `source`'s manifest and entry file into the library. The plugin
    /// arrives with nothing granted; `set_grants` is the only way to change
    /// that, and it is a separate decision by the user.
    pub fn install(&mut self, source: &Path) -> Result<Installed, LibraryError> {
        // A folder that holds no manifest is the ordinary mistake once the
        // source is something a user picked, so it says what it was looking for
        // rather than repeating the operating system.
        let manifest_bytes =
            fs::read(source.join(MANIFEST_FILE)).map_err(|error| match error.kind() {
                std::io::ErrorKind::NotFound => LibraryError::NotAPlugin(display(source)),
                _ => LibraryError::Unreadable(error),
            })?;
        let manifest = Manifest::parse(&manifest_bytes).map_err(LibraryError::Rejected)?;
        let entry = source.join(&manifest.entry);
        let size = fs::metadata(&entry)
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::NotFound => {
                    LibraryError::MissingEntry(manifest.id.clone(), manifest.entry.clone())
                }
                _ => LibraryError::Unreadable(error),
            })?
            .len();
        if size > MAX_SOURCE_BYTES {
            return Err(LibraryError::TooLarge(manifest.id, size));
        }
        let code = fs::read(&entry).map_err(LibraryError::Unreadable)?;
        self.install_bytes(&manifest_bytes, &code)
    }

    /// Installs a plugin from its manifest and code in hand: what `install`
    /// read from a folder, or a plugin ircx carries inside itself.
    pub fn install_bytes(
        &mut self,
        manifest_bytes: &[u8],
        code: &[u8],
    ) -> Result<Installed, LibraryError> {
        let manifest = Manifest::parse(manifest_bytes).map_err(LibraryError::Rejected)?;
        // Only an installed one may still be JavaScript: that is a plugin the
        // user already had. A new one has to be something this ircx can run.
        if manifest.needs_update() {
            return Err(LibraryError::Outdated(manifest.id));
        }
        let size = code.len() as u64;
        if size > MAX_SOURCE_BYTES {
            return Err(LibraryError::TooLarge(manifest.id, size));
        }
        if !code.starts_with(&COMPONENT_HEADER) {
            return Err(LibraryError::NotAComponent(manifest.id));
        }

        let directory = self.root.join(&manifest.id);
        fs::create_dir_all(&directory).map_err(LibraryError::Unreadable)?;
        fs::write(directory.join(MANIFEST_FILE), manifest_bytes)
            .map_err(LibraryError::Unreadable)?;
        fs::write(directory.join(&manifest.entry), code).map_err(LibraryError::Unreadable)?;

        // Installing over a plugin that is already here grants nothing either,
        // because the code is not the code the user answered for. An id is a
        // folder name and a manifest can claim any of them, so keeping the
        // grants would let a second install inherit the first one's answer and
        // act on it before anybody was asked again.
        let grants = Grants::default();
        write_grants(&directory, &grants)?;

        // Settings outlive an install over the plugin, as its data does: they
        // are what the user typed, and the new version may read them. Only
        // the ones it still declares, in a shape it still accepts, are kept.
        let file = read_settings(&directory);
        let values = settings::kept(&manifest.settings, file.values);
        let secrets_set = settings::secret_keys(&manifest.settings, file.secrets_set);
        let installed = Installed {
            manifest,
            grants,
            directory,
            values,
            secrets_set,
        };
        self.plugins
            .insert(installed.id().to_owned(), installed.clone());
        Ok(installed)
    }

    /// Offers a plugin ircx carries inside itself, such as Uploads.
    ///
    /// It is installed the first time, and updated in place while it is
    /// still the one ircx installed. One the user removed stays removed, and
    /// one of their own under the same id is theirs: neither is touched.
    /// `bundled.json` at the library's root keeps the manifest ircx installed,
    /// byte for byte, and a plugin whose `plugin.json` is not that one is not
    /// ircx's, whatever its id and version say.
    ///
    /// A first install grants nothing, as any install does. An update keeps
    /// what the user granted the version before, narrowed to what the new
    /// one asks for: it is the same plugin from the same source, the app the
    /// user already runs, and asking again on every ircx update would teach
    /// them to click yes.
    pub fn offer_bundled(
        &mut self,
        manifest_bytes: &[u8],
        code: &[u8],
    ) -> Result<Offered, LibraryError> {
        let manifest = Manifest::parse(manifest_bytes).map_err(LibraryError::Rejected)?;
        let offered_text = String::from_utf8_lossy(manifest_bytes).into_owned();
        let mut bundled = read_bundled(&self.root);
        let present = self.plugins.get(&manifest.id).cloned();
        let on_disk = present
            .as_ref()
            .and_then(|present| fs::read(present.directory.join(MANIFEST_FILE)).ok())
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
        let offered = match (bundled.get(&manifest.id), present, on_disk) {
            (Some(_), None, _) => return Ok(Offered::Declined),
            (None, Some(_), _) => return Ok(Offered::Theirs),
            (Some(ours), Some(_), on_disk) if on_disk.as_ref() != Some(ours) => {
                return Ok(Offered::Theirs)
            }
            (Some(ours), Some(_), _) if *ours == offered_text => return Ok(Offered::Current),
            (Some(_), Some(present), _) => {
                let kept = present.grants.narrowed_to(&manifest.requests);
                self.install_bytes(manifest_bytes, code)?;
                Offered::Updated(self.set_grants(&manifest.id, kept)?)
            }
            (None, None, _) => Offered::Installed(self.install_bytes(manifest_bytes, code)?),
        };
        bundled.insert(manifest.id.clone(), offered_text);
        write_bundled(&self.root, &bundled)?;
        Ok(offered)
    }

    /// Grants are explicit and revocable: this writes exactly what it is given,
    /// so revoking is granting less, and granting nothing is uninstalling in
    /// everything but the files.
    pub fn set_grants(&mut self, id: &str, grants: Grants) -> Result<Installed, LibraryError> {
        let installed = self
            .plugins
            .get_mut(id)
            .ok_or_else(|| LibraryError::Unknown(id.to_owned()))?;
        grants
            .within(&installed.manifest.requests)
            .map_err(|error| LibraryError::Refused(id.to_owned(), error))?;
        write_grants(&installed.directory, &grants)?;
        installed.grants = grants;
        Ok(installed.clone())
    }

    /// Keeps what the user entered in one of the plugin's ordinary settings,
    /// or clears it when `value` is `None`. Secrets are not kept here: the
    /// runtime puts those in the keyring, and calls [`Library::set_secret_set`].
    pub fn set_value(
        &mut self,
        id: &str,
        key: &str,
        value: Option<&str>,
    ) -> Result<Installed, LibraryError> {
        let installed = self
            .plugins
            .get_mut(id)
            .ok_or_else(|| LibraryError::Unknown(id.to_owned()))?;
        let spec = installed
            .manifest
            .settings
            .iter()
            .find(|spec| spec.key == key && !spec.is_secret())
            .ok_or_else(|| LibraryError::Setting(SettingError::Unknown(key.to_owned())))?;
        let mut values = installed.values.clone();
        match value {
            Some(value) => {
                let accepted = spec.accept(value).map_err(LibraryError::Setting)?;
                values.insert(key.to_owned(), accepted);
            }
            None => {
                values.remove(key);
            }
        }
        write_settings(&installed.directory, &values, &installed.secrets_set)?;
        installed.values = values;
        Ok(installed.clone())
    }

    /// Notes whether a secret setting holds something, after the runtime has
    /// put it in or taken it out of the keyring. The name only.
    pub fn set_secret_set(
        &mut self,
        id: &str,
        key: &str,
        set: bool,
    ) -> Result<Installed, LibraryError> {
        let installed = self
            .plugins
            .get_mut(id)
            .ok_or_else(|| LibraryError::Unknown(id.to_owned()))?;
        let mut secrets_set = installed.secrets_set.clone();
        if set {
            secrets_set.insert(key.to_owned());
        } else {
            secrets_set.remove(key);
        }
        write_settings(&installed.directory, &installed.values, &secrets_set)?;
        installed.secrets_set = secrets_set;
        Ok(installed.clone())
    }

    /// The files go first. Dropping the entry before the removal that can fail
    /// would leave a plugin the library has forgotten, its routes still
    /// standing, and its grants on disk to be read back at the next launch.
    pub fn remove(&mut self, id: &str) -> Result<(), LibraryError> {
        let installed = self
            .plugins
            .get(id)
            .ok_or_else(|| LibraryError::Unknown(id.to_owned()))?;
        fs::remove_dir_all(&installed.directory).map_err(LibraryError::Unreadable)?;
        self.plugins.remove(id);
        Ok(())
    }
}

fn read_installed(directory: &Path) -> Result<Installed, LibraryError> {
    let bytes = fs::read(directory.join(MANIFEST_FILE)).map_err(LibraryError::Unreadable)?;
    let manifest = Manifest::parse(&bytes).map_err(LibraryError::Rejected)?;
    // The directory a plugin lives in is its id, so a manifest cannot rename
    // itself into another plugin's storage after it was installed.
    if directory
        .file_name()
        .is_none_or(|name| name != manifest.id.as_str())
    {
        return Err(LibraryError::Misplaced(manifest.id));
    }

    let grants = match fs::read(directory.join(GRANTS_FILE)) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        Err(_) => Grants::default(),
    };
    // A grants file that outlived the manifest asking for those permissions
    // grants nothing; the user is asked again rather than kept to a promise
    // the new version did not make.
    let grants = match grants.within(&manifest.requests) {
        Ok(()) => grants,
        Err(_) => Grants::default(),
    };

    let file = read_settings(directory);
    let values = settings::kept(&manifest.settings, file.values);
    let secrets_set = settings::secret_keys(&manifest.settings, file.secrets_set);
    Ok(Installed {
        manifest,
        grants,
        directory: directory.to_path_buf(),
        values,
        secrets_set,
    })
}

/// `settings.json`: the ordinary values, and the names of the secrets that
/// are set. Never a secret's value.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct SettingsFile {
    #[serde(default)]
    values: BTreeMap<String, String>,
    #[serde(default)]
    secrets_set: BTreeSet<String>,
}

/// A settings file that cannot be read is a plugin with nothing entered yet,
/// which is what the user sees, rather than a plugin that cannot be listed.
fn read_settings(directory: &Path) -> SettingsFile {
    fs::read(directory.join(SETTINGS_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write_settings(
    directory: &Path,
    values: &BTreeMap<String, String>,
    secrets_set: &BTreeSet<String>,
) -> Result<(), LibraryError> {
    let file = SettingsFile {
        values: values.clone(),
        secrets_set: secrets_set.clone(),
    };
    let json = serde_json::to_vec_pretty(&file).map_err(LibraryError::Unwritable)?;
    fs::write(directory.join(SETTINGS_FILE), json).map_err(LibraryError::Unreadable)
}

/// Which plugins ircx installed itself, by id, with the manifest it
/// installed for each.
fn read_bundled(root: &Path) -> BTreeMap<String, String> {
    fs::read(root.join(BUNDLED_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write_bundled(root: &Path, bundled: &BTreeMap<String, String>) -> Result<(), LibraryError> {
    fs::create_dir_all(root).map_err(LibraryError::Unreadable)?;
    let json = serde_json::to_vec_pretty(bundled).map_err(LibraryError::Unwritable)?;
    fs::write(root.join(BUNDLED_FILE), json).map_err(LibraryError::Unreadable)
}

fn write_grants(directory: &Path, grants: &Grants) -> Result<(), LibraryError> {
    let json = serde_json::to_vec_pretty(grants).map_err(LibraryError::Unwritable)?;
    fs::write(directory.join(GRANTS_FILE), json).map_err(LibraryError::Unreadable)
}

fn display(path: &Path) -> String {
    path.display().to_string()
}

#[derive(Debug, thiserror::Error)]
pub enum LibraryError {
    #[error("the plugin folder could not be read: {0}")]
    Unreadable(#[source] std::io::Error),
    #[error("{0} holds no plugin.json, so there is no plugin in it to install")]
    NotAPlugin(String),
    #[error("the plugin \"{0}\" names {1} as its code, and there is no such file beside its plugin.json")]
    MissingEntry(String, String),
    #[error("the plugin's permissions could not be written: {0}")]
    Unwritable(#[source] serde_json::Error),
    #[error("that plugin cannot be installed: {0}")]
    Rejected(#[source] ManifestError),
    #[error("the plugin \"{0}\" cannot be given that: {1}")]
    Refused(String, #[source] ManifestError),
    #[error("the plugin \"{0}\" is {1} bytes of code, which is more than a plugin may be")]
    TooLarge(String, u64),
    #[error("the plugin \"{0}\" is not a WebAssembly component, so this ircx cannot run it")]
    NotAComponent(String),
    #[error("the plugin \"{0}\" is written in JavaScript, which this ircx no longer runs: install a version built for WebAssembly")]
    Outdated(String),
    #[error("the plugin \"{0}\" is installed under another name")]
    Misplaced(String),
    #[error("no plugin named \"{0}\" is installed")]
    Unknown(String),
    #[error("{0}")]
    Setting(#[source] SettingError),
}
