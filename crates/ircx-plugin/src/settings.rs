//! A plugin's settings: fields it declares in its manifest, which ircx draws
//! on the plugins page and the user fills in.
//!
//! The plugin never draws anything and never writes a value. It declares the
//! fields, the host draws them, and the plugin reads what the user entered
//! through `config-get`. Ordinary values are kept in `settings.json` beside
//! the plugin, which the host writes and the plugin cannot reach, so a plugin
//! cannot change its own settings behind the user's back. A `secret` is kept
//! in the operating system's keyring under the plugin's id, never in a file,
//! and a plugin reads one only if it was granted `use-secrets`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::manifest::ManifestError;

/// More than any settings page should ask, and a bound on what the manifest
/// can make the page draw.
pub const MAX_SETTINGS: usize = 32;
const MAX_OPTIONS: usize = 50;
const MAX_LABEL: usize = 80;
const MAX_HELP: usize = 300;
const MAX_KEY: usize = 48;
/// A URL, a header, a bucket name: nothing typed into a text field is longer.
pub const MAX_TEXT: usize = 2048;
/// Room for a long token or a private key's worth of base64.
pub const MAX_SECRET: usize = 8192;

/// One field the plugin asks the user to fill in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingSpec {
    /// What the plugin asks `config-get` for. Shaped like a command name.
    pub key: String,
    pub label: String,
    /// A line under the field, for what the label cannot say.
    #[serde(default)]
    pub help: String,
    #[serde(flatten)]
    pub kind: SettingKind,
}

/// The five kinds of field, and what each needs beyond a label.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum SettingKind {
    Text {
        #[serde(default)]
        default: Option<String>,
        /// The field holds an address, and the plugin may send requests to
        /// its host once the user has entered one: for a service the user
        /// chooses, such as their own upload server, which no manifest can
        /// name in advance. Entering the address is the grant, so the field
        /// only takes an `https://` URL, and `network-requests` must still
        /// be granted.
        #[serde(default)]
        reach: bool,
    },
    /// A password, token or key. Kept in the keyring, never shown again once
    /// entered, and read only with `use-secrets`.
    Secret,
    Toggle {
        #[serde(default)]
        default: bool,
    },
    Select {
        options: Vec<SelectOption>,
        #[serde(default)]
        default: Option<String>,
    },
    Number {
        #[serde(default)]
        default: Option<f64>,
        #[serde(default)]
        min: Option<f64>,
        #[serde(default)]
        max: Option<f64>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectOption {
    pub value: String,
    pub label: String,
}

impl SettingSpec {
    pub fn is_secret(&self) -> bool {
        matches!(self.kind, SettingKind::Secret)
    }

    /// Whether the plugin may reach the host of the address entered here.
    pub fn reaches(&self) -> bool {
        matches!(self.kind, SettingKind::Text { reach: true, .. })
    }

    /// What `config-get` answers when the user has entered nothing.
    pub fn default_value(&self) -> Option<String> {
        match &self.kind {
            SettingKind::Text { default, .. } => default.clone(),
            SettingKind::Secret => None,
            SettingKind::Toggle { default } => Some(default.to_string()),
            SettingKind::Select { default, .. } => default.clone(),
            SettingKind::Number { default, .. } => default.map(number),
        }
    }

    /// Checks a value the user entered and returns it as it is kept: a toggle
    /// as `true` or `false`, a number in its shortest form. The page draws
    /// fields that cannot produce most of these, and this is the floor under
    /// it, because a value from the window is input like any other.
    pub fn accept(&self, value: &str) -> Result<String, SettingError> {
        let label = &self.label;
        match &self.kind {
            SettingKind::Text { reach, .. } => {
                if value.chars().count() > MAX_TEXT {
                    return Err(SettingError::TooLong(label.clone()));
                }
                if value.chars().any(char::is_control) {
                    return Err(SettingError::Control(label.clone()));
                }
                if *reach && !value.is_empty() && reached_host(value).is_none() {
                    return Err(SettingError::NotAnAddress(label.clone()));
                }
                Ok(value.to_owned())
            }
            SettingKind::Secret => {
                if value.is_empty() {
                    return Err(SettingError::Empty(label.clone()));
                }
                if value.chars().count() > MAX_SECRET {
                    return Err(SettingError::TooLong(label.clone()));
                }
                Ok(value.to_owned())
            }
            SettingKind::Toggle { .. } => match value {
                "true" | "false" => Ok(value.to_owned()),
                _ => Err(SettingError::NotAChoice(label.clone())),
            },
            SettingKind::Select { options, .. } => {
                if options.iter().any(|option| option.value == value) {
                    Ok(value.to_owned())
                } else {
                    Err(SettingError::NotAChoice(label.clone()))
                }
            }
            SettingKind::Number { min, max, .. } => {
                let parsed: f64 = value
                    .trim()
                    .parse()
                    .ok()
                    .filter(|n: &f64| n.is_finite())
                    .ok_or_else(|| SettingError::NotANumber(label.clone()))?;
                if min.is_some_and(|min| parsed < min) || max.is_some_and(|max| parsed > max) {
                    return Err(SettingError::OutOfRange(label.clone()));
                }
                Ok(number(parsed))
            }
        }
    }

    fn check(&self) -> Result<(), ManifestError> {
        let key_shaped = !self.key.is_empty()
            && self.key.len() <= MAX_KEY
            && self
                .key
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            && !self.key.starts_with('-');
        if !key_shaped {
            return Err(ManifestError::Shape("setting key"));
        }
        if self.label.trim().is_empty() || self.label.chars().count() > MAX_LABEL {
            return Err(ManifestError::Setting(
                self.key.clone(),
                "needs a label of at most 80 characters",
            ));
        }
        if self.help.chars().count() > MAX_HELP {
            return Err(ManifestError::Setting(
                self.key.clone(),
                "has help longer than 300 characters",
            ));
        }
        match &self.kind {
            SettingKind::Text { default, .. } => {
                if let Some(default) = default {
                    self.default_accepted(default)?;
                }
            }
            SettingKind::Secret | SettingKind::Toggle { .. } => {}
            SettingKind::Select { options, default } => {
                if options.is_empty() || options.len() > MAX_OPTIONS {
                    return Err(ManifestError::Setting(
                        self.key.clone(),
                        "needs between 1 and 50 options",
                    ));
                }
                let mut seen = BTreeSet::new();
                for option in options {
                    if option.label.trim().is_empty()
                        || option.label.chars().count() > MAX_LABEL
                        || option.value.chars().count() > MAX_KEY
                        || !seen.insert(option.value.as_str())
                    {
                        return Err(ManifestError::Setting(
                            self.key.clone(),
                            "has an option without a label, too long, or named twice",
                        ));
                    }
                }
                if let Some(default) = default {
                    self.default_accepted(default)?;
                }
            }
            SettingKind::Number { default, min, max } => {
                let finite = [default, min, max]
                    .iter()
                    .all(|n| n.is_none_or(f64::is_finite));
                if !finite || matches!((min, max), (Some(min), Some(max)) if min > max) {
                    return Err(ManifestError::Setting(
                        self.key.clone(),
                        "has a range that holds no number",
                    ));
                }
                if let Some(default) = default {
                    self.default_accepted(&number(*default))?;
                }
            }
        }
        Ok(())
    }

    fn default_accepted(&self, default: &str) -> Result<(), ManifestError> {
        self.accept(default).map(drop).map_err(|_| {
            ManifestError::Setting(self.key.clone(), "has a default it would refuse itself")
        })
    }
}

/// Checks the settings a manifest declares, together.
pub(crate) fn check(settings: &[SettingSpec]) -> Result<(), ManifestError> {
    if settings.len() > MAX_SETTINGS {
        return Err(ManifestError::Undeclared("declares more than 32 settings"));
    }
    let mut keys = BTreeSet::new();
    for setting in settings {
        setting.check()?;
        if !keys.insert(setting.key.as_str()) {
            return Err(ManifestError::Setting(
                setting.key.clone(),
                "is declared twice",
            ));
        }
    }
    Ok(())
}

/// The host of an address a `reach` field may hold, or `None` when it is not
/// one: only `https://`, because the user is choosing where their files and
/// credentials go, and a plain-text address would send them in the clear.
pub(crate) fn reached_host(value: &str) -> Option<String> {
    value
        .starts_with("https://")
        .then(|| crate::net::host_of(value))
        .flatten()
}

/// The shortest way to write `n` that reads back as `n`.
fn number(n: f64) -> String {
    format!("{n}")
}

/// Keeps only the values the manifest still declares, and only those it
/// would accept now. A setting removed or narrowed by a new version of the
/// plugin is forgotten rather than handed over in a shape it no longer
/// expects.
pub(crate) fn kept(
    settings: &[SettingSpec],
    values: BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    values
        .into_iter()
        .filter(|(key, value)| {
            settings
                .iter()
                .find(|setting| &setting.key == key)
                .is_some_and(|setting| !setting.is_secret() && setting.accept(value).is_ok())
        })
        .collect()
}

/// The names of secrets noted as set that the manifest still declares as
/// secrets.
pub(crate) fn secret_keys(settings: &[SettingSpec], set: BTreeSet<String>) -> BTreeSet<String> {
    set.into_iter()
        .filter(|key| {
            settings
                .iter()
                .any(|setting| &setting.key == key && setting.is_secret())
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SettingError {
    #[error("{0} is not one of this plugin's settings")]
    Unknown(String),
    #[error("{0} is longer than ircx keeps")]
    TooLong(String),
    #[error("{0} cannot hold line breaks or other control characters")]
    Control(String),
    #[error("{0} cannot be empty: clear it instead")]
    Empty(String),
    #[error("{0} has to be one of the choices offered")]
    NotAChoice(String),
    #[error("{0} has to be a number")]
    NotANumber(String),
    #[error("{0} is outside the range this plugin accepts")]
    OutOfRange(String),
    #[error("{0} has to be an address starting with https://")]
    NotAnAddress(String),
    #[error("{0} could not be kept: {1}")]
    Unkept(String, String),
}

/// Where a plugin's secrets are kept: the operating system's keyring, in the
/// app. Handed in, because the keyring belongs to `ircx-store`, and this crate
/// only ever asks for one plugin's entries by that plugin's id.
pub trait Secrets: Send + Sync {
    fn get(&self, plugin: &str, key: &str) -> Result<Option<String>, String>;
    fn set(&self, plugin: &str, key: &str, value: &str) -> Result<(), String>;
    fn delete(&self, plugin: &str, key: &str) -> Result<(), String>;
}

pub type SecretStore = Arc<dyn Secrets>;

/// For a host with nowhere to keep a secret. Reading finds nothing and
/// keeping one is refused, so a secret field says it cannot be saved rather
/// than pretending to.
pub fn no_secrets() -> SecretStore {
    struct Nowhere;
    impl Secrets for Nowhere {
        fn get(&self, _: &str, _: &str) -> Result<Option<String>, String> {
            Ok(None)
        }
        fn set(&self, _: &str, _: &str, _: &str) -> Result<(), String> {
            Err("there is nowhere on this computer to keep it".into())
        }
        fn delete(&self, _: &str, _: &str) -> Result<(), String> {
            Ok(())
        }
    }
    Arc::new(Nowhere)
}

/// Secrets kept in memory, for tests and nothing else.
pub fn memory_secrets() -> SecretStore {
    #[derive(Default)]
    struct Memory(Mutex<HashMap<(String, String), String>>);
    impl Memory {
        fn map(&self) -> std::sync::MutexGuard<'_, HashMap<(String, String), String>> {
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        }
    }
    impl Secrets for Memory {
        fn get(&self, plugin: &str, key: &str) -> Result<Option<String>, String> {
            Ok(self.map().get(&(plugin.into(), key.into())).cloned())
        }
        fn set(&self, plugin: &str, key: &str, value: &str) -> Result<(), String> {
            self.map().insert((plugin.into(), key.into()), value.into());
            Ok(())
        }
        fn delete(&self, plugin: &str, key: &str) -> Result<(), String> {
            self.map().remove(&(plugin.into(), key.into()));
            Ok(())
        }
    }
    Arc::new(Memory::default())
}

/// What a running plugin reads its settings from: what it declared, what the
/// user entered, and the keyring for its secrets. A snapshot, because the
/// runtime starts the plugin again whenever a value changes.
#[derive(Clone)]
pub struct Settings {
    pub plugin: String,
    pub specs: Vec<SettingSpec>,
    pub values: BTreeMap<String, String>,
    /// Which secrets the user entered. One not named here is not asked for:
    /// there is nothing to read, and asking could put a prompt on screen.
    pub secrets_set: BTreeSet<String>,
    pub secrets: SecretStore,
}

impl Settings {
    /// A plugin that declared nothing.
    pub fn none() -> Self {
        Self {
            plugin: String::new(),
            specs: Vec::new(),
            values: BTreeMap::new(),
            secrets_set: BTreeSet::new(),
            secrets: no_secrets(),
        }
    }

    pub(crate) fn spec(&self, key: &str) -> Option<&SettingSpec> {
        self.specs.iter().find(|spec| spec.key == key)
    }

    /// Whether `host` is the host of an address the user entered in a
    /// `reach` field. A default does not count: the user has to have typed
    /// it, or the manifest would be naming hosts by another route.
    pub(crate) fn reaches_host(&self, host: &str) -> bool {
        self.specs.iter().filter(|spec| spec.reaches()).any(|spec| {
            self.values
                .get(&spec.key)
                .and_then(|value| reached_host(value))
                .is_some_and(|reached| reached.eq_ignore_ascii_case(host))
        })
    }
}

impl std::fmt::Debug for Settings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Settings")
            .field("plugin", &self.plugin)
            .field("specs", &self.specs)
            .field("values", &self.values)
            .field("secrets_set", &self.secrets_set)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(kind: SettingKind) -> SettingSpec {
        SettingSpec {
            key: "field".into(),
            label: "Field".into(),
            help: String::new(),
            kind,
        }
    }

    #[test]
    fn a_manifest_spells_each_kind() {
        let settings: Vec<SettingSpec> = serde_json::from_str(
            r#"[
              {"key":"endpoint","label":"Endpoint","type":"text","default":"https://s3.example.com"},
              {"key":"secret-key","label":"Secret key","type":"secret"},
              {"key":"public","label":"Public links","type":"toggle","default":true},
              {"key":"method","label":"Method","type":"select",
               "options":[{"value":"s3","label":"S3"},{"value":"form","label":"A form"}],"default":"s3"},
              {"key":"expiry","label":"Days kept","type":"number","min":1,"max":365,"default":30}
            ]"#,
        )
        .expect("every kind parses");
        check(&settings).expect("and checks");
        assert!(settings[1].is_secret());
        assert_eq!(settings[2].default_value().as_deref(), Some("true"));
        assert_eq!(settings[4].default_value().as_deref(), Some("30"));
    }

    #[test]
    fn values_are_kept_in_one_spelling() {
        let toggle = spec(SettingKind::Toggle { default: false });
        assert_eq!(toggle.accept("true").as_deref(), Ok("true"));
        assert!(toggle.accept("yes").is_err());

        let number = spec(SettingKind::Number {
            default: None,
            min: Some(1.0),
            max: Some(10.0),
        });
        assert_eq!(number.accept(" 5.0 ").as_deref(), Ok("5"));
        assert_eq!(number.accept("2.5").as_deref(), Ok("2.5"));
        assert!(matches!(
            number.accept("11"),
            Err(SettingError::OutOfRange(_))
        ));
        assert!(matches!(
            number.accept("NaN"),
            Err(SettingError::NotANumber(_))
        ));
        assert!(matches!(
            number.accept("inf"),
            Err(SettingError::NotANumber(_))
        ));
    }

    #[test]
    fn a_select_takes_only_what_it_offers() {
        let select = spec(SettingKind::Select {
            options: vec![SelectOption {
                value: "s3".into(),
                label: "S3".into(),
            }],
            default: None,
        });
        assert!(select.accept("s3").is_ok());
        assert!(matches!(
            select.accept("S3"),
            Err(SettingError::NotAChoice(_))
        ));
    }

    #[test]
    fn text_takes_no_line_breaks_and_a_secret_is_never_empty() {
        let text = spec(SettingKind::Text {
            default: None,
            reach: false,
        });
        assert!(matches!(text.accept("a\nb"), Err(SettingError::Control(_))));
        assert!(text.accept("").is_ok(), "an empty text field is a value");
        assert!(matches!(
            text.accept(&"x".repeat(MAX_TEXT + 1)),
            Err(SettingError::TooLong(_))
        ));

        let secret = spec(SettingKind::Secret);
        assert!(matches!(secret.accept(""), Err(SettingError::Empty(_))));
    }

    #[test]
    fn a_manifest_cannot_declare_what_the_page_could_not_draw() {
        let bad: [&str; 7] = [
            r#"[{"key":"Bad Key","label":"x","type":"text"}]"#,
            r#"[{"key":"k","label":"","type":"text"}]"#,
            r#"[{"key":"k","label":"x","type":"select","options":[]}]"#,
            r#"[{"key":"k","label":"x","type":"select","options":[{"value":"a","label":"A"},{"value":"a","label":"B"}]}]"#,
            r#"[{"key":"k","label":"x","type":"select","options":[{"value":"a","label":"A"}],"default":"b"}]"#,
            r#"[{"key":"k","label":"x","type":"number","min":5,"max":1}]"#,
            r#"[{"key":"k","label":"x","type":"text"},{"key":"k","label":"y","type":"toggle"}]"#,
        ];
        for json in bad {
            let settings: Vec<SettingSpec> = serde_json::from_str(json).expect("it parses");
            assert!(check(&settings).is_err(), "{json} was accepted");
        }
    }

    #[test]
    fn a_value_the_manifest_no_longer_declares_is_forgotten() {
        let settings = vec![
            spec(SettingKind::Toggle { default: false }),
            SettingSpec {
                key: "token".into(),
                ..spec(SettingKind::Secret)
            },
        ];
        let values = BTreeMap::from([
            ("field".to_string(), "true".to_string()),
            ("gone".to_string(), "x".to_string()),
            // A secret never belongs in the file, whatever put it there.
            ("token".to_string(), "hunter2".to_string()),
        ]);
        assert_eq!(
            kept(&settings, values),
            BTreeMap::from([("field".to_string(), "true".to_string())])
        );
    }

    fn address() -> SettingSpec {
        spec(SettingKind::Text {
            default: Some("https://catbox.moe/user/api.php".into()),
            reach: true,
        })
    }

    /// Entering an address is a grant, so an address field takes only one
    /// that names a host over https: a plain `http://` one would send files
    /// and tokens in the clear, and anything else names no host at all.
    #[test]
    fn an_address_field_takes_only_an_https_address() {
        let field = address();
        assert!(field.accept("https://files.example.com/{name}").is_ok());
        assert!(field.accept("").is_ok(), "empty is not set");
        for refused in [
            "http://files.example.com",
            "files.example.com",
            "https://",
            "https://user@evil.example/",
        ] {
            assert!(
                matches!(field.accept(refused), Err(SettingError::NotAnAddress(_))),
                "{refused}"
            );
        }
    }

    /// The host the user typed is reachable, and only that one: the
    /// default is the manifest's choice, and a manifest names its hosts in
    /// `hosts`, where the install dialogue shows them.
    #[test]
    fn only_an_address_the_user_entered_reaches_its_host() {
        let mut settings = Settings {
            specs: vec![address()],
            ..Settings::none()
        };
        assert!(
            !settings.reaches_host("catbox.moe"),
            "a default grants nothing"
        );

        settings
            .values
            .insert("field".into(), "https://Up.Example.com:8443/x".into());
        assert!(settings.reaches_host("up.example.com"));
        assert!(!settings.reaches_host("example.com"));

        let mut plain = spec(SettingKind::Text {
            default: None,
            reach: false,
        });
        plain.key = "other".into();
        settings.specs.push(plain);
        settings
            .values
            .insert("other".into(), "https://elsewhere.example".into());
        assert!(
            !settings.reaches_host("elsewhere.example"),
            "a field that does not reach grants nothing"
        );
    }
}
