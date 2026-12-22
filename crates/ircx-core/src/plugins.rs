//! Slash commands that belong to a plugin.

use std::sync::Arc;
use std::time::Duration;

use ircx_ipc::{
    ChatMessage, CommandOutcome, ComposerAction, InstalledPlugin, MessageKind, PluginActionIcon,
    PluginCommand, PluginGrants, PluginPermission, PluginPermissionInfo, PluginSetting,
    PluginSettingKind, PluginSettingOption,
};
use ircx_net::http::request::{BodyPart, Request, RequestBody, RequestPolicy};
use ircx_net::http::{fetch, FetchPolicy};
use ircx_plugin::{
    ActionIcon, ActionRequest, ArrivedMessage, CommandReply, CommandRequest, ContextMessage,
    Failure, Fetched, Fetcher, Grants, Installed, OutgoingAnswer, OutgoingRequest, Permission,
    PluginAction, PluginBody, PluginFailure, PluginPart, PluginRequest, PluginResponse,
    PluginRuntime, Route, SettingKind, SettingSpec, Transformer,
};

use crate::dispatch;
use crate::session::{Action, SessionState, SERVER_TARGET};
use crate::text;

/// How many recent messages a plugin granted `read-messages` is handed.
pub const CONTEXT_MESSAGES: u32 = 50;

/// Consecutive failed batches before an on-arrival hook is dropped for the
/// session.
pub const HOOK_STRIKES: u32 = 3;

/// An answer a plugin reads, not a download.
const MAX_FETCH_BYTES: usize = 256 * 1024;

/// What an annotator is handed: the messages in one batch that a person said.
pub fn spoken(messages: &[ChatMessage]) -> Vec<ArrivedMessage> {
    messages
        .iter()
        .filter(|message| is_speech(message))
        .map(arrived)
        .collect()
}

/// What a notification rule is asked about: the messages in one batch it could
/// still change the answer for.
pub fn worth_raising(
    messages: &[ChatMessage],
    nick: &str,
    words: &[String],
) -> Vec<ArrivedMessage> {
    messages
        .iter()
        .filter(|message| {
            is_speech(message)
                && !message.sender.is_self
                && !text::raises(&message.text, nick, words)
        })
        .map(arrived)
        .collect()
}

fn is_speech(message: &ChatMessage) -> bool {
    matches!(
        message.kind,
        MessageKind::Privmsg | MessageKind::Notice | MessageKind::Action
    )
}

pub(crate) fn arrived(message: &ChatMessage) -> ArrivedMessage {
    ArrivedMessage {
        id: message.id.clone(),
        nick: message.sender.nick.clone(),
        text: message.text.clone(),
        time: message.timestamp.clone(),
    }
}

/// A command on its way to the plugin that owns it.
#[derive(Debug, Clone)]
pub struct PluginCall {
    pub route: Route,
    pub request: CommandRequest,
}

impl PluginCall {
    /// Whether the caller should read the conversation's recent messages and
    /// put them in `request.messages`.
    pub fn wants_messages(&self) -> bool {
        self.route.reads_messages(&self.request.target)
    }

    pub fn with_messages(mut self, messages: Vec<ChatMessage>) -> Self {
        self.request.messages = messages
            .into_iter()
            .map(|message| ContextMessage {
                nick: message.sender.nick,
                text: message.text,
                time: message.timestamp,
            })
            .collect();
        self
    }
}

impl SessionState {
    /// The plugin call `input` names, if it is a slash command that no built-in
    /// claims and some installed plugin owns.
    pub fn plugin_command(
        &self,
        runtime: &PluginRuntime,
        target: &str,
        input: &str,
    ) -> Option<PluginCall> {
        // A command needs a server the same way a built-in does; without one,
        // this falls through to `dispatch`, which says so in the usual words.
        if !self.registered {
            return None;
        }
        let (name, args) = dispatch::slash_command(input)?;
        if dispatch::is_builtin(&name) {
            return None;
        }
        let route = runtime.route(&name)?;
        Some(PluginCall {
            request: CommandRequest {
                command: route.command.clone(),
                args: args.to_owned(),
                target: target.to_owned(),
                nick: self.nick.clone(),
                messages: Vec::new(),
            },
            route,
        })
    }

    /// Applies what a plugin's command produced.
    pub fn apply_plugin(
        &mut self,
        call: &PluginCall,
        answer: Result<CommandReply, PluginFailure>,
    ) -> (CommandOutcome, Vec<Action>) {
        self.apply_plugin_reply(&call.request.target, &call.route.plugin, answer)
    }

    /// The same, for an answer that did not come from a typed command: an
    /// action the user pressed, or a request finishing.
    pub fn apply_plugin_reply(
        &mut self,
        target: &str,
        plugin: &str,
        answer: Result<CommandReply, PluginFailure>,
    ) -> (CommandOutcome, Vec<Action>) {
        let outcome = match answer {
            Ok(reply) => {
                for out in reply.sends {
                    for message in self.say(&out.target, &out.text, MessageKind::Privmsg, None) {
                        self.append(message);
                    }
                }
                if let Some(content) = reply.content {
                    self.note_block_via(target, &content, Some(plugin));
                }
                CommandOutcome::Handled
            }
            Err(failure) => CommandOutcome::Rejected(failure.to_string()),
        };
        (outcome, self.drain())
    }

    /// The line `input` says in `target`, as the plugins that may change it are
    /// handed it: plain text, a line started with `//`, or `/me`.
    pub fn outgoing_line(&self, target: &str, input: &str) -> Option<OutgoingRequest> {
        if !self.registered || target == SERVER_TARGET {
            return None;
        }
        let (text, action) = match input.strip_prefix('/') {
            None => (input.to_owned(), false),
            Some(rest) => match rest.strip_prefix('/') {
                Some(escaped) => (format!("/{escaped}"), false),
                None => match dispatch::slash_command(input)? {
                    (name, args) if name == "me" => (args.to_owned(), true),
                    _ => return None,
                },
            },
        };
        if text.trim().is_empty() {
            return None;
        }
        Some(OutgoingRequest {
            target: target.to_owned(),
            nick: self.nick.clone(),
            text,
            action,
        })
    }

    /// Sends a line the plugins have been through, as the user's own.
    pub fn submit_line(
        &mut self,
        line: &OutgoingRequest,
        reply_to: Option<&str>,
    ) -> (CommandOutcome, Vec<Action>) {
        let kind = match line.action {
            true => MessageKind::Action,
            false => MessageKind::Privmsg,
        };
        let outcome = self.say_here(&line.target, &line.text, kind, reply_to);
        (outcome, self.drain())
    }

    /// An action as the plugin receives it, or `None` before registration: a
    /// button that sends needs a server, as a command does.
    pub fn plugin_action(
        &self,
        target: &str,
        action: &str,
        files: Vec<std::path::PathBuf>,
    ) -> Option<ActionRequest> {
        self.registered.then(|| ActionRequest {
            action: action.to_owned(),
            target: target.to_owned(),
            nick: self.nick.clone(),
            files,
        })
    }
}

/// How a plugin granted `network-requests` reaches the network.
pub fn network_for_plugins(handle: tokio::runtime::Handle) -> Fetcher {
    Arc::new(move |request| {
        let policy = FetchPolicy {
            max_bytes: MAX_FETCH_BYTES,
            timeout: request.budget.max(Duration::from_millis(1)),
            accept: "application/json, text/*;q=0.9, */*;q=0.5".into(),
            ..FetchPolicy::default()
        };
        let fetched = handle
            .block_on(fetch(&request.url, &policy))
            .map_err(|error| error.to_string())?;
        let body = String::from_utf8(fetched.body)
            .map_err(|_| format!("{} answered with something that is not text", request.url))?;
        Ok(Fetched { body })
    })
}

/// How long a plugin's request may go without a byte moving either way before
/// it is given up on.
pub const REQUEST_IDLE: Duration = Duration::from_secs(60);

/// A plugin's request as `ircx-net` sends it.
pub fn request_for(request: &PluginRequest) -> (Request, RequestPolicy) {
    (
        Request {
            method: request.method.clone(),
            url: request.url.clone(),
            headers: request.headers.clone(),
            body: match &request.body {
                PluginBody::Empty => RequestBody::Empty,
                PluginBody::Bytes(bytes) => RequestBody::Bytes(bytes.clone()),
                PluginBody::File(path) => RequestBody::File(path.clone()),
                PluginBody::Parts(parts) => RequestBody::Parts(
                    parts
                        .iter()
                        .map(|part| match part {
                            PluginPart::Bytes(bytes) => BodyPart::Bytes(bytes.clone()),
                            PluginPart::File(path) => BodyPart::File(path.clone()),
                        })
                        .collect(),
                ),
            },
        },
        RequestPolicy {
            idle: REQUEST_IDLE,
            allow_local_addresses: request.user_named_host,
            ..RequestPolicy::default()
        },
    )
}

/// What a plugin is told its request came to.
pub fn response_of(
    sent: Result<ircx_net::http::request::Response, ircx_net::http::HttpError>,
) -> Result<PluginResponse, String> {
    sent.map(|response| PluginResponse {
        status: response.status,
        headers: response.headers,
        body: response.body,
    })
    .map_err(|error| error.to_string())
}

/// A button as the composer draws it.
pub fn describe_action(action: &PluginAction) -> ComposerAction {
    ComposerAction {
        plugin: action.plugin.clone(),
        plugin_name: action.plugin_name.clone(),
        id: action.action.id.clone(),
        label: action.action.label.clone(),
        picks_files: action.action.picks_files,
        icon: action.action.icon().map(drawn),
    }
}

fn drawn(icon: ActionIcon) -> PluginActionIcon {
    match icon {
        ActionIcon::Paperclip => PluginActionIcon::Paperclip,
        ActionIcon::Upload => PluginActionIcon::Upload,
        ActionIcon::Image => PluginActionIcon::Image,
        ActionIcon::Link => PluginActionIcon::Link,
        ActionIcon::Code => PluginActionIcon::Code,
        ActionIcon::Smile => PluginActionIcon::Smile,
        ActionIcon::Clock => PluginActionIcon::Clock,
    }
}

/// Every permission a plugin may ask for, with the words the install dialogue
/// shows for it.
pub fn describe_permissions() -> Vec<PluginPermissionInfo> {
    Permission::ALL
        .into_iter()
        .map(|permission| PluginPermissionInfo {
            permission: sent(permission),
            summary: permission.summary().to_owned(),
        })
        .collect()
}

/// An installed plugin as the window shows it, with what the manifest asks for
/// beside what the user allowed.
pub fn describe_plugin(installed: &Installed) -> InstalledPlugin {
    let manifest = &installed.manifest;
    InstalledPlugin {
        id: manifest.id.clone(),
        name: manifest.name.clone(),
        version: manifest.version.clone(),
        description: manifest.description.clone(),
        commands: manifest
            .commands
            .iter()
            .map(|command| PluginCommand {
                name: command.name.clone(),
                summary: command.summary.clone(),
            })
            .collect(),
        requests: listed(&manifest.requests),
        grants: listed(&installed.grants),
        needs_update: installed.needs_update(),
        settings: manifest
            .settings
            .iter()
            .map(|spec| describe_setting(installed, spec))
            .collect(),
    }
}

/// A secret's value is never read here: the window is told it is set and
/// nothing else, so the keyring is the only place it exists.
fn describe_setting(installed: &Installed, spec: &SettingSpec) -> PluginSetting {
    let (kind, options, min, max) = match &spec.kind {
        SettingKind::Text { .. } => (PluginSettingKind::Text, Vec::new(), None, None),
        SettingKind::Secret => (PluginSettingKind::Secret, Vec::new(), None, None),
        SettingKind::Toggle { .. } => (PluginSettingKind::Toggle, Vec::new(), None, None),
        SettingKind::Select { options, .. } => (
            PluginSettingKind::Select,
            options
                .iter()
                .map(|option| PluginSettingOption {
                    value: option.value.clone(),
                    label: option.label.clone(),
                })
                .collect(),
            None,
            None,
        ),
        SettingKind::Number { min, max, .. } => (PluginSettingKind::Number, Vec::new(), *min, *max),
    };
    let (value, is_set) = if spec.is_secret() {
        (None, installed.secrets_set.contains(&spec.key))
    } else {
        let value = installed.values.get(&spec.key).cloned();
        let is_set = value.is_some();
        (value, is_set)
    };
    PluginSetting {
        key: spec.key.clone(),
        label: spec.label.clone(),
        help: spec.help.clone(),
        kind,
        options,
        min,
        max,
        default: spec.default_value(),
        value,
        is_set,
        reaches: spec.reaches(),
    }
}

/// What the user chose in the install dialogue, in the shape the library
/// enforces.
pub fn chosen_grants(grants: PluginGrants) -> Grants {
    Grants {
        permissions: grants.permissions.into_iter().map(enforced).collect(),
        channels: grants.channels,
        hosts: grants.hosts,
    }
}

fn listed(grants: &Grants) -> PluginGrants {
    PluginGrants {
        permissions: grants.permissions.iter().copied().map(sent).collect(),
        channels: grants.channels.clone(),
        hosts: grants.hosts.clone(),
    }
}

/// The permissions are spelled once in `ircx-plugin`, which enforces them, and
/// once in `ircx-ipc`, which carries them to the window.
fn sent(permission: Permission) -> PluginPermission {
    match permission {
        Permission::ReadMessages => PluginPermission::ReadMessages,
        Permission::SendMessages => PluginPermission::SendMessages,
        Permission::AddCommands => PluginPermission::AddCommands,
        Permission::StoreLocalData => PluginPermission::StoreLocalData,
        Permission::AccessChannels => PluginPermission::AccessChannels,
        Permission::NetworkRequests => PluginPermission::NetworkRequests,
        Permission::RenderContent => PluginPermission::RenderContent,
        Permission::AnnotateMessages => PluginPermission::AnnotateMessages,
        Permission::RaiseNotifications => PluginPermission::RaiseNotifications,
        Permission::UseSecrets => PluginPermission::UseSecrets,
        Permission::AddActions => PluginPermission::AddActions,
        Permission::ReadPickedFiles => PluginPermission::ReadPickedFiles,
        Permission::TransformOutgoing => PluginPermission::TransformOutgoing,
    }
}

fn enforced(permission: PluginPermission) -> Permission {
    match permission {
        PluginPermission::ReadMessages => Permission::ReadMessages,
        PluginPermission::SendMessages => Permission::SendMessages,
        PluginPermission::AddCommands => Permission::AddCommands,
        PluginPermission::StoreLocalData => Permission::StoreLocalData,
        PluginPermission::AccessChannels => Permission::AccessChannels,
        PluginPermission::NetworkRequests => Permission::NetworkRequests,
        PluginPermission::RenderContent => Permission::RenderContent,
        PluginPermission::AnnotateMessages => Permission::AnnotateMessages,
        PluginPermission::RaiseNotifications => Permission::RaiseNotifications,
        PluginPermission::UseSecrets => Permission::UseSecrets,
        PluginPermission::AddActions => Permission::AddActions,
        PluginPermission::ReadPickedFiles => Permission::ReadPickedFiles,
        PluginPermission::TransformOutgoing => Permission::TransformOutgoing,
    }
}

/// Runs a pressed action on the blocking pool, as [`run_plugin`] does a
/// command.
pub async fn press_action(
    runtime: Arc<PluginRuntime>,
    plugin: String,
    request: ActionRequest,
) -> Result<CommandReply, PluginFailure> {
    let named = plugin.clone();
    let ran = tokio::task::spawn_blocking(move || runtime.press(&plugin, request)).await;
    ran.unwrap_or_else(|_| {
        Err(PluginFailure {
            plugin: named,
            failure: Failure::Host("the task running it did not finish".into()),
        })
    })
}

/// Tells the plugin its request finished, on the blocking pool.
pub async fn request_done(
    runtime: Arc<PluginRuntime>,
    plugin: String,
    id: u64,
    result: Result<PluginResponse, String>,
) -> Result<CommandReply, PluginFailure> {
    let named = plugin.clone();
    let ran = tokio::task::spawn_blocking(move || runtime.request_done(&plugin, id, result)).await;
    ran.unwrap_or_else(|_| {
        Err(PluginFailure {
            plugin: named,
            failure: Failure::Host("the task running it did not finish".into()),
        })
    })
}

/// Runs the call on a thread of the blocking pool, so a plugin spending its
/// whole deadline costs the connection task nothing but the wait.
pub async fn run_plugin(
    runtime: Arc<PluginRuntime>,
    call: &PluginCall,
) -> Result<CommandReply, PluginFailure> {
    let plugin = call.route.plugin.clone();
    let (route, request) = (call.route.clone(), call.request.clone());
    let ran = tokio::task::spawn_blocking(move || runtime.run(&route, request)).await;
    match ran {
        Ok(answer) => answer,
        Err(_) => Err(PluginFailure {
            plugin,
            failure: Failure::Host("the task running it did not finish".into()),
        }),
    }
}

/// Runs `line` through each plugin in `transformers`, in order, on the blocking
/// pool, and gives back what is left to send.
pub async fn transform_line(
    runtime: Arc<PluginRuntime>,
    transformers: Vec<Transformer>,
    line: OutgoingRequest,
) -> Result<OutgoingRequest, String> {
    let ran = tokio::task::spawn_blocking(move || {
        let mut line = line;
        for transformer in &transformers {
            match runtime.transform(transformer, line.clone()) {
                Ok(OutgoingAnswer::Keep) => {}
                Ok(OutgoingAnswer::Replace(text)) => line.text = text,
                Ok(OutgoingAnswer::Stop(reason)) => {
                    return Err(format!(
                        "The plugin \"{}\" kept this from being sent: {reason}",
                        transformer.plugin
                    ));
                }
                Err(failure) => {
                    return Err(format!(
                        "{failure}, so this was not sent. Settings → Plugins can turn it off."
                    ));
                }
            }
        }
        Ok(line)
    })
    .await;
    ran.unwrap_or_else(|_| Err("A plugin could not be run, so this was not sent.".into()))
}
