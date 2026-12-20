//! What a plugin declares about itself, and what the user granted it.
//!
//! A manifest is written by the plugin author and says what the plugin wants.
//! [`Grants`] in the same shape says what the user allowed, and only the second
//! one is ever enforced. Nothing may be granted that was not asked for, so the
//! install dialogue and the enforcement points read from the same list.

use std::collections::BTreeSet;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::settings::{self, SettingSpec};

/// Longest a plugin id, command name or channel may be. Ids and commands
/// become a directory name and a `/word`, so both stay short.
const MAX_NAME: usize = 48;
/// More buttons than the composer has room to offer for one plugin.
const MAX_ACTIONS: usize = 8;

/// The twelve grants documented in `docs/plugins.md`. One variant each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Permission {
    ReadMessages,
    SendMessages,
    AddCommands,
    StoreLocalData,
    AccessChannels,
    NetworkRequests,
    RenderContent,
    AnnotateMessages,
    RaiseNotifications,
    UseSecrets,
    AddActions,
    ReadPickedFiles,
    TransformOutgoing,
}

impl Permission {
    pub const ALL: [Self; 13] = [
        Self::ReadMessages,
        Self::SendMessages,
        Self::AddCommands,
        Self::StoreLocalData,
        Self::AccessChannels,
        Self::NetworkRequests,
        Self::RenderContent,
        Self::AnnotateMessages,
        Self::RaiseNotifications,
        Self::UseSecrets,
        Self::AddActions,
        Self::ReadPickedFiles,
        Self::TransformOutgoing,
    ];

    /// The name in a manifest.
    pub fn name(self) -> &'static str {
        match self {
            Self::ReadMessages => "read-messages",
            Self::SendMessages => "send-messages",
            Self::AddCommands => "add-commands",
            Self::StoreLocalData => "store-local-data",
            Self::AccessChannels => "access-channels",
            Self::NetworkRequests => "network-requests",
            Self::RenderContent => "render-content",
            Self::AnnotateMessages => "annotate-messages",
            Self::RaiseNotifications => "raise-notifications",
            Self::UseSecrets => "use-secrets",
            Self::AddActions => "add-actions",
            Self::ReadPickedFiles => "read-picked-files",
            Self::TransformOutgoing => "transform-outgoing",
        }
    }

    /// What it lets the plugin do, for the install dialogue. Written for
    /// someone who has never heard the word capability.
    pub fn summary(self) -> &'static str {
        match self {
            Self::ReadMessages => "Read the recent messages in the conversation it is used in",
            Self::SendMessages => {
                "Send messages under your nick, which nobody else can tell from your own"
            }
            Self::AddCommands => "Add slash commands you can type",
            Self::StoreLocalData => "Keep its own settings and data on this computer",
            Self::AccessChannels => "Work in the channels you choose, and no others",
            Self::NetworkRequests => "Fetch data from the websites it names",
            Self::RenderContent => "Show text in your conversations",
            Self::AnnotateMessages => {
                "Read every message as it arrives in the channels you choose, and show its own note beside them"
            }
            Self::RaiseNotifications => {
                "Read every message as it arrives in the channels you choose, and mark ones worth interrupting you for"
            }
            Self::UseSecrets => {
                "Read the passwords and keys you enter in its settings, which ircx keeps in your keyring"
            }
            Self::AddActions => "Add buttons beside where you type",
            Self::ReadPickedFiles => {
                "Read the files you pick or drop for it, and no others, and send them where it may fetch from"
            }
            Self::TransformOutgoing => {
                "Read what you send in the channels you choose before it is sent, and change it or stop it"
            }
        }
    }
}

impl fmt::Display for Permission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A permission set with the two scopes that need more than a yes.
///
/// The same type is both the request in a manifest and the grant the user
/// gave, so [`Grants::within`] can check one against the other.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grants {
    #[serde(default)]
    pub permissions: BTreeSet<Permission>,
    /// Which conversations `read-messages` and `send-messages` reach. `*` is
    /// every one of them, and is a choice the user has to make explicitly.
    #[serde(default)]
    pub channels: Vec<String>,
    /// Hosts `network-requests` may reach. Matched exactly; no wildcard.
    #[serde(default)]
    pub hosts: Vec<String>,
}

impl Grants {
    /// The set a plugin that only adds a command and prints an answer needs.
    pub fn command_only() -> Self {
        Self {
            permissions: [Permission::AddCommands, Permission::RenderContent]
                .into_iter()
                .collect(),
            ..Self::default()
        }
    }

    pub fn holds(&self, permission: Permission) -> bool {
        self.permissions.contains(&permission)
    }

    /// Whether the plugin may read or write in `target`. Channel access is a
    /// permission of its own, so a plugin granted `send-messages` and no
    /// channels can send nowhere.
    pub fn reaches(&self, target: &str) -> bool {
        self.holds(Permission::AccessChannels)
            && self
                .channels
                .iter()
                .any(|allowed| allowed == "*" || allowed.eq_ignore_ascii_case(target))
    }

    pub fn reaches_host(&self, host: &str) -> bool {
        self.holds(Permission::NetworkRequests)
            && self
                .hosts
                .iter()
                .any(|allowed| allowed.eq_ignore_ascii_case(host))
    }

    /// What of this grant a plugin asking for `requested` may keep: the
    /// permissions, channels and hosts it still asks for, and nothing else.
    pub fn narrowed_to(&self, requested: &Self) -> Self {
        let wildcard = requested.channels.iter().any(|channel| channel == "*");
        Self {
            permissions: self
                .permissions
                .intersection(&requested.permissions)
                .copied()
                .collect(),
            channels: self
                .channels
                .iter()
                .filter(|channel| {
                    wildcard
                        || requested
                            .channels
                            .iter()
                            .any(|asked| asked.eq_ignore_ascii_case(channel))
                })
                .cloned()
                .collect(),
            hosts: self
                .hosts
                .iter()
                .filter(|host| {
                    requested
                        .hosts
                        .iter()
                        .any(|asked| asked.eq_ignore_ascii_case(host))
                })
                .cloned()
                .collect(),
        }
    }

    /// Refuses a grant of anything the plugin did not ask for. The user can
    /// always give less: fewer permissions, fewer channels, fewer hosts.
    pub fn within(&self, requested: &Self) -> Result<(), ManifestError> {
        if let Some(extra) = self.permissions.difference(&requested.permissions).next() {
            return Err(ManifestError::NotRequested(extra.to_string()));
        }
        let wildcard = requested.channels.iter().any(|channel| channel == "*");
        for channel in &self.channels {
            let asked = wildcard
                || requested
                    .channels
                    .iter()
                    .any(|allowed| allowed.eq_ignore_ascii_case(channel));
            if !asked {
                return Err(ManifestError::NotRequested(channel.clone()));
            }
        }
        for host in &self.hosts {
            if !requested
                .hosts
                .iter()
                .any(|allowed| allowed.eq_ignore_ascii_case(host))
            {
                return Err(ManifestError::NotRequested(host.clone()));
            }
        }
        Ok(())
    }
}

/// A button the plugin adds beside the composer. Declared, like a command, so
/// the composer can draw it without starting the plugin, and drawn by the host:
/// the plugin names it and says whether it wants files, and nothing else.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct ActionSpec {
    /// What `on-action` is told was pressed. Shaped like a command name.
    pub id: String,
    pub label: String,
    /// Whether pressing it first asks the user for files, which the plugin is
    /// then handed. Needs `read-picked-files`.
    #[serde(default)]
    pub picks_files: bool,
    /// One of the glyphs ircx draws, by name. The plugin chooses among them
    /// and supplies none of its own: see [`ActionIcon`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

impl ActionSpec {
    /// The glyph it is drawn with, or `None` for its label. A manifest naming
    /// one ircx does not draw is refused at install, so this is `None` only
    /// when it named none.
    pub fn icon(&self) -> Option<ActionIcon> {
        self.icon.as_deref().and_then(ActionIcon::named)
    }
}

/// The glyphs a composer action may be drawn with. A closed set the host
/// draws, as a setting's kinds are: a plugin that could hand over its own
/// image could draw a padlock or the client's own send button beside the
/// composer, and an SVG is a document, not a picture. Growing the set is a
/// change to ircx, not to a plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionIcon {
    Paperclip,
    Upload,
    Image,
    Link,
    Code,
    Smile,
    Clock,
}

impl ActionIcon {
    pub const ALL: [Self; 7] = [
        Self::Paperclip,
        Self::Upload,
        Self::Image,
        Self::Link,
        Self::Code,
        Self::Smile,
        Self::Clock,
    ];

    /// What a manifest calls it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Paperclip => "paperclip",
            Self::Upload => "upload",
            Self::Image => "image",
            Self::Link => "link",
            Self::Code => "code",
            Self::Smile => "smile",
            Self::Clock => "clock",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|icon| icon.name() == name)
    }
}

/// A slash command the plugin adds. Declared here rather than discovered at
/// load, so typing `/thing` can find the plugin that owns it without starting
/// a runtime first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandSpec {
    pub name: String,
    #[serde(default)]
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    /// The WebAssembly component, relative to the plugin's own directory. A
    /// `.js` entry is a plugin from before the move to WebAssembly: it still
    /// reads, so it can be listed and removed, and never runs.
    pub entry: String,
    #[serde(default)]
    pub commands: Vec<CommandSpec>,
    /// Declared for the reason commands are: a conversation where no installed
    /// plugin annotates costs nothing, because nothing has to start a runtime
    /// to find that out.
    #[serde(default)]
    pub annotates: bool,
    /// Declared for the same reason `annotates` is.
    #[serde(default)]
    pub notifies: bool,
    /// Declared for the same reason again: a line is sent without waiting on
    /// any plugin unless one that declares this was granted it.
    #[serde(default)]
    pub transforms: bool,
    /// Fields the plugins page draws for the user to fill in, and the plugin
    /// reads with `config-get`.
    #[serde(default)]
    pub settings: Vec<SettingSpec>,
    /// Buttons the composer draws for it.
    #[serde(default)]
    pub actions: Vec<ActionSpec>,
    /// What the plugin asks for. What it gets is the `Grants` beside it in the
    /// library, which the user wrote.
    #[serde(flatten)]
    pub requests: Grants,
}

impl Manifest {
    /// Parses and checks a `plugin.json`. Everything a plugin says about
    /// itself is hostile input: the id becomes a directory name and the entry
    /// becomes a path, so both are checked before either is used.
    pub fn parse(source: &[u8]) -> Result<Self, ManifestError> {
        let manifest: Self = serde_json::from_slice(source).map_err(ManifestError::Malformed)?;
        manifest.check()?;
        Ok(manifest)
    }

    /// Whether this is a JavaScript plugin from an earlier ircx. It is kept,
    /// with its grants and data, until the user removes or replaces it.
    pub fn needs_update(&self) -> bool {
        self.entry.ends_with(".js")
    }

    fn check(&self) -> Result<(), ManifestError> {
        check_name("id", &self.id)?;
        if self.name.trim().is_empty() {
            return Err(ManifestError::Missing("name"));
        }
        if self.version.trim().is_empty() {
            return Err(ManifestError::Missing("version"));
        }
        check_entry(&self.entry)?;

        for command in &self.commands {
            check_name("command", &command.name)?;
        }
        if !self.commands.is_empty() && !self.requests.holds(Permission::AddCommands) {
            return Err(ManifestError::Undeclared(
                "declares commands without asking for add-commands",
            ));
        }
        if self.annotates && !self.requests.holds(Permission::AnnotateMessages) {
            return Err(ManifestError::Undeclared(
                "annotates without asking for annotate-messages",
            ));
        }
        if self.notifies && !self.requests.holds(Permission::RaiseNotifications) {
            return Err(ManifestError::Undeclared(
                "notifies without asking for raise-notifications",
            ));
        }
        if self.transforms != self.requests.holds(Permission::TransformOutgoing) {
            return Err(ManifestError::Undeclared(
                "must both declare transforms and ask for transform-outgoing, or neither",
            ));
        }
        if self.requests.holds(Permission::AccessChannels) && self.requests.channels.is_empty() {
            return Err(ManifestError::Undeclared(
                "asks for access-channels without naming a channel",
            ));
        }
        // Reading and sending are both scoped by `reaches`, so either one
        // without `access-channels` reaches nothing at all. Refused here rather
        // than granted and inert, because the install dialogue would otherwise
        // offer the user a permission that cannot do anything once allowed.
        let scoped_to_channels = self.requests.holds(Permission::SendMessages)
            || self.requests.holds(Permission::ReadMessages)
            || self.requests.holds(Permission::AnnotateMessages)
            || self.requests.holds(Permission::RaiseNotifications)
            || self.requests.holds(Permission::TransformOutgoing);
        if scoped_to_channels && !self.requests.holds(Permission::AccessChannels) {
            return Err(ManifestError::Undeclared(
                "asks to send or read messages without asking for access-channels, which is what says where",
            ));
        }
        settings::check(&self.settings)?;
        if self.actions.len() > MAX_ACTIONS {
            return Err(ManifestError::Undeclared("declares more than 8 actions"));
        }
        let mut action_ids = BTreeSet::new();
        for action in &self.actions {
            check_name("action", &action.id)?;
            if action.label.trim().is_empty() || action.label.chars().count() > MAX_NAME {
                return Err(ManifestError::Undeclared(
                    "declares an action without a short label",
                ));
            }
            if !action_ids.insert(action.id.as_str()) {
                return Err(ManifestError::Undeclared("declares an action twice"));
            }
            if let Some(icon) = &action.icon {
                if ActionIcon::named(icon).is_none() {
                    return Err(ManifestError::Icon(action.id.clone(), icon.clone()));
                }
            }
        }
        if !self.actions.is_empty() && !self.requests.holds(Permission::AddActions) {
            return Err(ManifestError::Undeclared(
                "declares actions without asking for add-actions",
            ));
        }
        // As with secrets: the permission and the thing it opens come
        // together, or the install dialogue offers something that does nothing.
        let picks = self.actions.iter().any(|action| action.picks_files);
        if picks && !self.requests.holds(Permission::ReadPickedFiles) {
            return Err(ManifestError::Undeclared(
                "has an action that picks files without asking for read-picked-files",
            ));
        }
        if !picks && self.requests.holds(Permission::ReadPickedFiles) {
            return Err(ManifestError::Undeclared(
                "asks for read-picked-files without an action that picks files",
            ));
        }
        // A secret field is only worth filling in if the plugin may read it,
        // and the permission is only worth granting if there is a secret to
        // read. Either without the other is a manifest mistake, said at
        // install rather than discovered as a field that does nothing.
        let has_secret = self.settings.iter().any(SettingSpec::is_secret);
        if has_secret && !self.requests.holds(Permission::UseSecrets) {
            return Err(ManifestError::Undeclared(
                "declares a secret setting without asking for use-secrets",
            ));
        }
        if !has_secret && self.requests.holds(Permission::UseSecrets) {
            return Err(ManifestError::Undeclared(
                "asks for use-secrets without declaring a secret setting",
            ));
        }
        // A host comes from the manifest or from an address the user enters,
        // and the permission is worth granting only if one of them can name
        // one.
        let reaches = self.settings.iter().any(SettingSpec::reaches);
        if self.requests.holds(Permission::NetworkRequests)
            && self.requests.hosts.is_empty()
            && !reaches
        {
            return Err(ManifestError::Undeclared(
                "asks for network-requests without naming a host",
            ));
        }
        if reaches && !self.requests.holds(Permission::NetworkRequests) {
            return Err(ManifestError::Undeclared(
                "declares a setting that reaches a host without asking for network-requests",
            ));
        }
        // `*` is a channel word, not a host one. `Grants::reaches` reads it as
        // "any" and `Grants::reaches_host` does not, deliberately — the
        // permission the user is shown says "Fetch data from the websites it
        // names", and a wildcard would be the opposite of naming them.
        //
        // Refused here rather than left to fail later. A manifest can say
        // `"channels": ["*"]` and the shipped examples do, so `"hosts": ["*"]`
        // is the obvious next thing to write — and it installed, granted, and
        // then refused every request one at a time, with nothing pointing back
        // at the manifest. #384.
        if self.requests.hosts.iter().any(|host| host == "*") {
            return Err(ManifestError::Undeclared(
                "asks for network-requests with * as a host, which reaches nothing: \
                 name each host it fetches from",
            ));
        }
        for channel in &self.requests.channels {
            if channel != "*" && channel.len() > MAX_NAME {
                return Err(ManifestError::Undeclared(
                    "names a channel that is too long",
                ));
            }
        }
        Ok(())
    }
}

fn check_name(what: &'static str, value: &str) -> Result<(), ManifestError> {
    let shaped = !value.is_empty()
        && value.len() <= MAX_NAME
        && value
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !value.starts_with('-');
    match shaped {
        true => Ok(()),
        false => Err(ManifestError::Shape(what)),
    }
}

/// The entry has to name a file inside the plugin's own directory. A path with
/// a separator or a `..` in it is an attempt to read something else.
fn check_entry(entry: &str) -> Result<(), ManifestError> {
    let shaped = (entry.ends_with(".wasm") || entry.ends_with(".js"))
        && entry.len() <= MAX_NAME
        && !entry.contains(['/', '\\'])
        && entry != ".."
        && !entry.starts_with('.');
    match shaped {
        true => Ok(()),
        false => Err(ManifestError::Shape("entry")),
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ManifestError {
    #[error("its plugin.json could not be read: {0}")]
    Malformed(#[source] serde_json::Error),
    #[error("its plugin.json has no {0}")]
    Missing(&'static str),
    #[error("its {0} is not a name a plugin may use")]
    Shape(&'static str),
    #[error("it {0}")]
    Undeclared(&'static str),
    #[error("it never asked for {0}, so it cannot be granted")]
    NotRequested(String),
    #[error("its setting {0} {1}")]
    Setting(String, &'static str),
    #[error("its action {0} asks for an icon ircx does not draw: {1}")]
    Icon(String, String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asking(hosts: &str) -> Result<Manifest, ManifestError> {
        Manifest::parse(
            format!(
                r#"{{"id":"probe","name":"Probe","version":"1.0.0","entry":"main.wasm",
                    "description":"a probe","permissions":["network-requests"],
                    "hosts":{hosts}}}"#
            )
            .as_bytes(),
        )
    }

    /// `*` is a channel word. `Grants::reaches` reads it as "any" and
    /// `Grants::reaches_host` does not — so a manifest asking for it installed,
    /// granted, and then refused every request one at a time with nothing
    /// pointing back at the manifest. The shipped examples all say
    /// `"channels": ["*"]`, which is what makes it the obvious thing to write.
    /// #384.
    #[test]
    fn a_wildcard_host_is_refused_at_the_manifest() {
        let refused = asking(r#"["*"]"#).expect_err("a wildcard host reaches nothing");
        assert!(
            matches!(refused, ManifestError::Undeclared(said) if said.contains("reaches nothing")),
            "got {refused:?}"
        );
    }

    #[test]
    fn a_wildcard_among_named_hosts_is_refused_too() {
        assert!(asking(r#"["example.com","*"]"#).is_err());
    }

    #[test]
    fn named_hosts_are_what_it_wants() {
        let manifest = asking(r#"["example.com","api.example.com"]"#).expect("names two hosts");
        assert_eq!(manifest.requests.hosts.len(), 2);
    }

    /// The channel side is unchanged, and is the reason the host side reads as
    /// an oversight rather than a rule.
    #[test]
    fn a_wildcard_channel_is_still_how_you_say_anywhere() {
        let manifest = Manifest::parse(
            br#"{"id":"probe","name":"Probe","version":"1.0.0","entry":"main.wasm",
                "description":"a probe","permissions":["access-channels"],
                "channels":["*"]}"#,
        )
        .expect("a wildcard channel is allowed");
        assert!(manifest.requests.reaches("#anywhere"));
    }

    fn with_actions(permissions: &str, actions: &str) -> Result<Manifest, ManifestError> {
        Manifest::parse(
            format!(
                r#"{{"id":"probe","name":"Probe","version":"1.0.0","entry":"main.wasm",
                    "description":"a probe","permissions":{permissions},
                    "actions":{actions}}}"#
            )
            .as_bytes(),
        )
    }

    #[test]
    fn an_action_needs_add_actions() {
        let refused = with_actions("[]", r#"[{"id":"upload","label":"Upload"}]"#)
            .expect_err("an action without the permission");
        assert!(refused.to_string().contains("add-actions"), "{refused}");
        let manifest = with_actions(
            r#"["add-actions"]"#,
            r#"[{"id":"upload","label":"Upload"}]"#,
        )
        .expect("an action with the permission");
        assert_eq!(manifest.actions.len(), 1);
        assert!(!manifest.actions[0].picks_files, "picking files is opt-in");
    }

    /// Both ways, as a secret field and `use-secrets` are: a permission that
    /// opens nothing is a line in the install dialogue that means nothing.
    #[test]
    fn picking_files_and_reading_them_come_together() {
        let picks = r#"[{"id":"upload","label":"Upload","picks-files":true}]"#;
        let refused = with_actions(r#"["add-actions"]"#, picks).expect_err("picks without reading");
        assert!(
            refused.to_string().contains("read-picked-files"),
            "{refused}"
        );
        assert!(with_actions(r#"["add-actions","read-picked-files"]"#, picks).is_ok());

        let plain = r#"[{"id":"ping","label":"Ping"}]"#;
        let refused = with_actions(r#"["add-actions","read-picked-files"]"#, plain)
            .expect_err("reading with nothing to read");
        assert!(
            refused.to_string().contains("without an action"),
            "{refused}"
        );
    }

    #[test]
    fn actions_are_named_once_and_labelled() {
        let granted = r#"["add-actions"]"#;
        assert!(with_actions(
            granted,
            r#"[{"id":"a","label":"A"},{"id":"a","label":"B"}]"#
        )
        .is_err());
        assert!(with_actions(granted, r#"[{"id":"a","label":"  "}]"#).is_err());
        assert!(with_actions(granted, r#"[{"id":"Not a name","label":"A"}]"#).is_err());
        let nine: Vec<String> = (0..9)
            .map(|n| format!(r#"{{"id":"a{n}","label":"A"}}"#))
            .collect();
        assert!(with_actions(granted, &format!("[{}]", nine.join(","))).is_err());
    }

    /// A plugin names one of the host's glyphs or none, and a name the host
    /// does not draw is refused rather than drawn as the label: the author
    /// asked for a picture, and a silent fallback hides the typo.
    #[test]
    fn an_action_icon_is_one_the_host_draws() {
        let granted = r#"["add-actions"]"#;
        for icon in ActionIcon::ALL {
            let manifest = with_actions(
                granted,
                &format!(r#"[{{"id":"a","label":"A","icon":"{}"}}]"#, icon.name()),
            )
            .expect("a glyph the host draws");
            assert_eq!(manifest.actions[0].icon(), Some(icon));
        }
        let plain = with_actions(granted, r#"[{"id":"a","label":"A"}]"#).expect("no icon");
        assert_eq!(plain.actions[0].icon(), None);

        for unknown in ["rocket", "Paperclip", "", "data:image/svg+xml,<svg/>"] {
            let refused = with_actions(
                granted,
                &format!(
                    r#"[{{"id":"a","label":"A","icon":{}}}]"#,
                    serde_json::json!(unknown)
                ),
            )
            .expect_err(unknown);
            assert_eq!(
                refused.to_string(),
                format!("its action a asks for an icon ircx does not draw: {unknown}")
            );
        }
    }
}
