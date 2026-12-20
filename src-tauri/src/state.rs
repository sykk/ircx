use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ircx_core::{
    chosen_grants, describe_plugin, spawn_network_with_plugins, LibraryError, NetworkHandle,
    PluginRuntime, SessionCommand, SessionConfig,
};
#[cfg(feature = "dcc")]
use ircx_ipc::Transfer;
use ircx_ipc::{
    AppSnapshot, ComposerAction, ConnectionStatus, InstalledPlugin, IrcxEvent, Network,
    NetworkConfig, NetworkId, PluginGrants, SaslStatus, Severity, TargetName,
};
use ircx_store::{OpenTarget, Store, StoreError};
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;
use tracing::warn;

mod networks;
mod plugins;

pub use plugins::plugin_secrets;
mod settings;

/// How long a command waits for its network task before reporting the network
/// as unresponsive. Long enough to cover a busy archive write, short enough
/// that the UI does not appear to hang.
const REPLY_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a command whose answer is the server's may go unanswered before the
/// window stops waiting on it.
///
/// A backstop rather than a service level: a request the server refuses is
/// answered by `FAIL`, and one it will never answer because the connection went
/// is answered when the session drops its readers. What is left for this to
/// catch is a connected server that has gone quiet, so it is set long enough
/// that a link merely slow — 45 seconds a page, in the run that found #491 —
/// answers well inside it.
const ROUND_TRIP_TIMEOUT: Duration = Duration::from_secs(60);
/// Ceiling on how long closing the app waits for QUIT to reach the servers.
const SHUTDOWN_GRACE: Duration = Duration::from_millis(1_500);
const DEFAULT_QUIT: &str = "ircx";

fn looks_like_channel(target: &str) -> bool {
    target
        .chars()
        .next()
        .is_some_and(|first| matches!(first, '#' | '&' | '+' | '!'))
}

pub struct App {
    store: Arc<Store>,
    /// How many messages the retention window took on this launch. Held rather
    /// than announced: pruning happens before any network exists, so there is
    /// no console to say it in, and the archive sheet is where somebody who set
    /// a window goes looking for its effect.
    pruned: Mutex<u64>,
    events: mpsc::Sender<IrcxEvent>,
    /// `None` when the plugin library could not be opened. The client runs
    /// without it: an unreadable folder is not a reason to lose the client.
    plugins: Option<Arc<PluginRuntime>>,
    /// The lock is held only long enough to clone a command sender out or to
    /// swap a handle. Every `.await` in this file happens after the guard has
    /// been dropped: Tauri runs commands concurrently, so a guard living
    /// across a send would let one blocked network stall every other command.
    networks: Mutex<HashMap<NetworkId, NetworkHandle>>,
    /// Whether the close button hides the window rather than ending the
    /// session. Held here as well as in the archive because the window's close
    /// handler runs on the main thread and has no way to await a read: it has
    /// to answer before the window goes.
    close_to_tray: AtomicBool,
}

impl App {
    pub fn new(
        store: Arc<Store>,
        events: mpsc::Sender<IrcxEvent>,
        plugins: Option<Arc<PluginRuntime>>,
    ) -> Self {
        // An unreadable preference is not a reason to refuse to start, and the
        // default it falls back to is the recoverable one either way: a window
        // that hid can be shown again from the icon it hid to.
        let close_to_tray = AtomicBool::new(store.close_to_tray().unwrap_or(true));
        Self {
            store,
            pruned: Mutex::new(0),
            events,
            plugins,
            networks: Mutex::new(HashMap::new()),
            close_to_tray,
        }
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    /// Loads every configured network into the frontend and dials the ones the
    /// user asked to start with.
    pub async fn start(&self) {
        self.prune_the_archive();
        let configs = match self.store.list_networks() {
            Ok(configs) => configs,
            Err(error) => {
                warn!(%error, "could not read the network list");
                self.publish(IrcxEvent::Notice {
                    network: None,
                    severity: Severity::Error,
                    text: "Your saved networks could not be read".into(),
                    detail: Some(error.to_string()),
                })
                .await;
                return;
            }
        };

        for config in configs {
            let Some(id) = config.id.clone() else {
                continue;
            };
            self.publish(IrcxEvent::NetworkUpdated {
                network: offline(&id, &config),
            })
            .await;

            if config.auto_connect {
                if let Err(text) = self.connect(&id).await {
                    self.publish(IrcxEvent::Notice {
                        network: Some(id),
                        severity: Severity::Error,
                        text,
                        detail: None,
                    })
                    .await;
                }
            }
        }
    }

    /// Applies whatever retention windows are set, before anything is drawn.
    ///
    /// A window is an instruction and acting on it every launch is what the
    /// setting means. It is said rather than done quietly: the first time an
    /// archive shrinks, somebody should be able to find out why, and a count
    /// nobody reads costs nothing.
    fn prune_the_archive(&self) {
        match self.store.prune() {
            Ok(removed) => {
                if let Ok(mut held) = self.pruned.lock() {
                    *held = removed;
                }
            }
            Err(error) => warn!(%error, "could not apply the archive's retention window"),
        }
    }

    /// How many messages the last launch removed, for the one screen that
    /// asked for the window in the first place.
    pub fn pruned_on_launch(&self) -> u64 {
        self.pruned.lock().map(|held| *held).unwrap_or(0)
    }

    /// Every configured network, live state where there is a session and a
    /// disconnected placeholder where there is not.
    pub async fn snapshot(&self) -> Result<AppSnapshot, String> {
        let configs = self.store.list_networks().map_err(describe)?;
        let mut snapshot = AppSnapshot {
            networks: Vec::new(),
            channels: Vec::new(),
            queries: Vec::new(),
            drafts: self
                .store
                .list_drafts()
                .map_err(describe)?
                .into_iter()
                .map(|(network, target)| ircx_ipc::DraftTarget { network, target })
                .collect(),
        };

        for config in configs {
            let Some(id) = config.id.clone() else {
                continue;
            };
            match self
                .ask(&id, |reply| SessionCommand::Snapshot { reply })
                .await
            {
                Ok((network, mut channels, mut queries)) => {
                    snapshot.networks.push(network);
                    snapshot.channels.append(&mut channels);
                    snapshot.queries.append(&mut queries);
                }
                Err(_) => snapshot.networks.push(offline(&id, &config)),
            }
        }

        Ok(snapshot)
    }

    /// Sends QUIT everywhere, gives the goodbyes a moment, and waits for the
    /// archive however long it needs.
    pub async fn shutdown(&self) {
        let handles: Vec<NetworkHandle> = self.guard().drain().map(|(_, handle)| handle).collect();
        let writes: Vec<_> = handles.iter().map(NetworkHandle::writes).collect();
        let closing: Vec<_> = handles
            .into_iter()
            .map(|handle| tokio::spawn(handle.shutdown(Some(DEFAULT_QUIT.into()))))
            .collect();

        let _ = timeout(SHUTDOWN_GRACE, async {
            for task in closing {
                let _ = task.await;
            }
        })
        .await;
        // The grace bounds the goodbye, not the record. A session that could
        // not finish in time still queued its writes, and the writer threads
        // die with the process — leaving now is how what was said would go
        // quietly missing.
        for writer in writes {
            writer.drained().await;
        }
    }

    async fn publish(&self, event: IrcxEvent) {
        if self.events.send(event).await.is_err() {
            warn!("the event pump stopped before the event could be sent");
        }
    }

    fn guard(&self) -> MutexGuard<'_, HashMap<NetworkId, NetworkHandle>> {
        self.networks.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn offline(id: &NetworkId, config: &NetworkConfig) -> Network {
    Network {
        id: id.clone(),
        name: config.name.clone(),
        host: config.host.clone(),
        port: config.port,
        tls: config.tls,
        status: ConnectionStatus::Disconnected,
        configured_nick: config.nick.clone(),
        current_nick: None,
        sasl: SaslStatus::NotConfigured,
        caps_enabled: Vec::new(),
        lag_ms: None,
    }
}

/// `StoreError`'s messages are already written as sentences for a person.
pub fn describe(error: StoreError) -> String {
    error.to_string()
}

/// So are `LibraryError`'s.
pub fn describe_library(error: LibraryError) -> String {
    error.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ircx_core::{network_for_plugins, CommandSpec, Grants, Manifest, PluginLimits};
    use ircx_ipc::{HistoryRequest, PluginPermission, TargetName};
    use std::path::PathBuf;

    /// A network that will never answer: the port refuses immediately, so the
    /// session task is alive and idle in its reconnect wait.
    fn dead_config(name: &str) -> NetworkConfig {
        NetworkConfig {
            id: None,
            name: name.into(),
            host: "127.0.0.1".into(),
            port: 1,
            tls: false,
            tls_verify: false,
            nick: "ircx".into(),
            alt_nicks: vec![],
            username: "ircx".into(),
            realname: "ircx".into(),
            sasl: None,
            connect_commands: vec![],
            autojoin: vec![],
            auto_connect: false,
            client_certificate: None,
            socks5_proxy: None,
            quit_message: None,
            part_message: None,
            away_message: None,
        }
    }

    /// The event channel has to keep draining: a full one stops every session.
    fn app() -> App {
        App::new(store(), events(), None)
    }

    /// The same, with a plugin library under `root`. The directory does not
    /// exist yet, which is the state a first launch is in.
    fn plugin_app(root: &Path) -> App {
        let runtime = PluginRuntime::open(
            root.join("plugins"),
            PluginLimits::default(),
            network_for_plugins(tokio::runtime::Handle::current()),
        )
        .expect("open the plugin library");
        App::new(store(), events(), Some(Arc::new(runtime)))
    }

    fn store() -> Arc<Store> {
        Arc::new(Store::open_in_memory().expect("in-memory store"))
    }

    fn events() -> mpsc::Sender<IrcxEvent> {
        let (events, mut inbox) = mpsc::channel(256);
        tokio::spawn(async move { while inbox.recv().await.is_some() {} });
        events
    }

    /// A plugin as an author would ship it: a manifest asking for what it needs
    /// and one component, in the folder the user would pick. It asks for
    /// `add-commands` and `render-content` and for nothing else, so a grant of
    /// anything else is one the manifest never made.
    fn author(root: &Path, id: &str) -> PathBuf {
        let manifest = Manifest {
            id: id.into(),
            name: format!("{id} for tests"),
            version: "1.0.0".into(),
            description: String::new(),
            entry: "main.wasm".into(),
            annotates: false,
            notifies: false,
            transforms: false,
            commands: vec![CommandSpec {
                name: id.into(),
                summary: format!("what {id} does"),
            }],
            requests: Grants::command_only(),
            settings: Vec::new(),
            actions: Vec::new(),
        };
        let directory = root.join(format!("{id}-source"));
        std::fs::create_dir_all(&directory).expect("write a plugin");
        let json = serde_json::to_vec(&manifest).expect("a manifest serialises");
        std::fs::write(directory.join("plugin.json"), json).expect("write the manifest");
        // Installed and granted here, never run, so a component's header is
        // all of one the library looks at.
        std::fs::write(
            directory.join("main.wasm"),
            [0x00, 0x61, 0x73, 0x6d, 0x0d, 0x00, 0x01, 0x00],
        )
        .expect("write the code");
        directory
    }

    /// #491. The page arrived 45 seconds after it was asked for, and the five
    /// seconds `ask` allows had already reported the network as having stopped
    /// responding — a sentence about a session that will not take a command,
    /// over a server that was answering.
    #[tokio::test(start_paused = true)]
    async fn a_page_the_server_is_slow_with_is_not_a_network_that_has_stopped() {
        let app = app();
        let id = app.save_network(dead_config("Libera.Chat")).await.unwrap();
        let (_reply, answer) = oneshot::channel::<bool>();

        let waited = app.answered_in_time(&id, answer).await.unwrap();

        assert_eq!(waited, None);
    }

    #[tokio::test(start_paused = true)]
    async fn the_server_answering_inside_the_deadline_is_the_answer() {
        let app = app();
        let id = app.save_network(dead_config("Libera.Chat")).await.unwrap();
        let (reply, answer) = oneshot::channel();
        tokio::spawn(async move {
            tokio::time::sleep(ROUND_TRIP_TIMEOUT / 2).await;
            let _ = reply.send(true);
        });

        let answered = app.answered_in_time(&id, answer).await.unwrap();

        assert_eq!(answered, Some(true));
    }

    /// A session that dropped the reply is gone, which is the one case here
    /// that is the network and not the server.
    #[tokio::test(start_paused = true)]
    async fn a_reply_dropped_without_an_answer_names_the_network() {
        let app = app();
        let id = app.save_network(dead_config("Libera.Chat")).await.unwrap();
        let (reply, answer) = oneshot::channel::<bool>();
        drop(reply);

        let error = app.answered_in_time(&id, answer).await.unwrap_err();

        assert_eq!(
            error,
            "Libera.Chat stopped responding — reconnect it and try again"
        );
    }

    #[tokio::test]
    async fn a_command_for_an_unconnected_network_names_it() {
        let app = app();
        let id = app.save_network(dead_config("Libera.Chat")).await.unwrap();

        let error = app
            .tell(
                &id,
                SessionCommand::Join {
                    channel: "#ircx".into(),
                    key: None,
                },
            )
            .await
            .unwrap_err();

        assert_eq!(error, "Not connected to Libera.Chat — connect first");
    }

    #[tokio::test]
    async fn the_snapshot_lists_a_configured_network_as_disconnected() {
        let app = app();
        let id = app.save_network(dead_config("Libera.Chat")).await.unwrap();

        let snapshot = app.snapshot().await.unwrap();

        assert_eq!(snapshot.networks.len(), 1);
        let network = &snapshot.networks[0];
        assert_eq!(network.id, id);
        assert_eq!(network.status, ConnectionStatus::Disconnected);
    }

    #[tokio::test]
    async fn connecting_twice_is_refused_rather_than_doubled() {
        let app = app();
        let id = app.save_network(dead_config("Libera.Chat")).await.unwrap();

        app.connect(&id).await.unwrap();
        let error = app.connect(&id).await.unwrap_err();

        assert!(
            error.contains("Already connected to Libera.Chat"),
            "{error}"
        );
        app.shutdown().await;
    }

    /// #130: a network that keeps failing alternates between `Failed` and
    /// `Reconnecting`, so somebody asking it to stop may press at a moment when
    /// the handle has already gone. Answering "not connected" to that reads as a
    /// refusal rather than as the thing they asked for.
    #[tokio::test]
    async fn disconnecting_something_already_stopped_is_not_an_error() {
        let app = app();
        let id = app.save_network(dead_config("Libera.Chat")).await.unwrap();

        app.disconnect(&id, None).await.expect("nothing to stop");

        app.connect(&id).await.unwrap();
        app.disconnect(&id, None).await.expect("a session to stop");
        app.disconnect(&id, None).await.expect("stopped twice");
    }

    #[tokio::test]
    async fn removing_a_network_forgets_its_config() {
        let app = app();
        let id = app.save_network(dead_config("Libera.Chat")).await.unwrap();
        app.connect(&id).await.unwrap();

        app.remove_network(&id).await.unwrap();

        assert!(app.store().list_networks().unwrap().is_empty());
        assert!(app.snapshot().await.unwrap().networks.is_empty());
    }

    /// The removal, whatever came before it. `save_network` publishes a
    /// `NetworkUpdated` of its own, so the closing is not the first thing on
    /// the channel and reading one event reads that one instead.
    async fn removal(inbox: &mut mpsc::Receiver<IrcxEvent>) -> IrcxEvent {
        let waiting = async {
            loop {
                match inbox.recv().await.expect("the channel is still open") {
                    event @ (IrcxEvent::ChannelRemoved { .. } | IrcxEvent::QueryRemoved { .. }) => {
                        return event
                    }
                    _ => continue,
                }
            }
        };
        timeout(Duration::from_secs(5), waiting)
            .await
            .expect("a removal is published")
    }

    #[tokio::test]
    async fn closing_a_channel_while_disconnected_forgets_it_and_reports_it() {
        let (events, mut inbox) = mpsc::channel(16);
        let app = App::new(store(), events, None);
        let id = app.save_network(dead_config("Libera.Chat")).await.unwrap();
        app.store()
            .remember_target(&id, &OpenTarget::Channel("#ircx".into()))
            .unwrap();

        app.close_target(&id, &"#ircx".into()).await.unwrap();

        assert!(app.store().open_targets(&id).unwrap().is_empty());
        assert!(matches!(
            removal(&mut inbox).await,
            IrcxEvent::ChannelRemoved { network, name }
            if network == id && name == "#ircx"
        ));
    }

    #[tokio::test]
    async fn closing_a_query_while_disconnected_forgets_it_and_reports_it() {
        let (events, mut inbox) = mpsc::channel(16);
        let app = App::new(store(), events, None);
        let id = app.save_network(dead_config("Libera.Chat")).await.unwrap();
        app.store()
            .remember_target(&id, &OpenTarget::Query("sable".into()))
            .unwrap();

        app.close_target(&id, &"sable".into()).await.unwrap();

        assert!(app.store().open_targets(&id).unwrap().is_empty());
        assert!(matches!(
            removal(&mut inbox).await,
            IrcxEvent::QueryRemoved { network, nick }
            if network == id && nick == "sable"
        ));
    }

    /// Installing is not consenting: the plugin arrives with what it asked for
    /// on the record and nothing allowed.
    #[tokio::test]
    async fn an_installed_plugin_is_granted_nothing() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let app = plugin_app(root.path());

        let installed = app
            .install_plugin(&author(root.path(), "greeter"))
            .await
            .unwrap();

        assert_eq!(installed.id, "greeter");
        assert_eq!(
            installed.requests.permissions,
            vec![
                PluginPermission::AddCommands,
                PluginPermission::RenderContent
            ]
        );
        assert_eq!(installed.grants, PluginGrants::default());
        assert_eq!(app.list_plugins().unwrap().len(), 1);
    }

    /// The manifest is the ceiling. A dialogue that offered more than the
    /// plugin asked for would be granting on the user's behalf.
    #[tokio::test]
    async fn granting_what_a_plugin_never_asked_for_is_refused_by_name() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let app = plugin_app(root.path());
        app.install_plugin(&author(root.path(), "greeter"))
            .await
            .unwrap();

        let error = app
            .set_plugin_grants(
                "greeter",
                PluginGrants {
                    permissions: vec![PluginPermission::SendMessages],
                    ..PluginGrants::default()
                },
            )
            .await
            .unwrap_err();

        assert!(error.contains("greeter"), "{error}");
        assert!(error.contains("send-messages"), "{error}");
        assert_eq!(
            app.list_plugins().unwrap()[0].grants,
            PluginGrants::default(),
            "a refused grant changes nothing"
        );
    }

    /// Revoking is granting less, so it goes through the same call.
    #[tokio::test]
    async fn granting_less_takes_a_permission_back() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let app = plugin_app(root.path());
        let installed = app
            .install_plugin(&author(root.path(), "greeter"))
            .await
            .unwrap();
        app.set_plugin_grants("greeter", installed.requests.clone())
            .await
            .unwrap();

        let narrowed = app
            .set_plugin_grants(
                "greeter",
                PluginGrants {
                    permissions: vec![PluginPermission::AddCommands],
                    ..PluginGrants::default()
                },
            )
            .await
            .unwrap();

        assert_eq!(
            narrowed.grants.permissions,
            vec![PluginPermission::AddCommands]
        );
        assert_eq!(
            app.list_plugins().unwrap()[0].grants.permissions,
            vec![PluginPermission::AddCommands]
        );
    }

    /// A secret goes to the store's keyring and the window is told only that
    /// it is set; an ordinary value comes back as itself.
    #[tokio::test]
    async fn a_secret_setting_is_kept_in_the_keyring_and_never_sent_back() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let store = store();
        let runtime = PluginRuntime::open(
            root.path().join("plugins"),
            PluginLimits::default(),
            network_for_plugins(tokio::runtime::Handle::current()),
        )
        .expect("open the plugin library")
        .with_secrets(plugin_secrets(Arc::clone(&store)));
        let app = App::new(Arc::clone(&store), events(), Some(Arc::new(runtime)));

        let source = author(root.path(), "uploader");
        let mut manifest: serde_json::Value =
            serde_json::from_slice(&std::fs::read(source.join("plugin.json")).unwrap()).unwrap();
        manifest["permissions"] =
            serde_json::json!(["add-commands", "render-content", "use-secrets"]);
        manifest["settings"] = serde_json::json!([
            {"key": "endpoint", "label": "Endpoint", "type": "text"},
            {"key": "token", "label": "Token", "type": "secret"}
        ]);
        std::fs::write(source.join("plugin.json"), manifest.to_string()).unwrap();
        app.install_plugin(&source).await.unwrap();

        app.set_plugin_setting("uploader", "endpoint", Some("https://up.example".into()))
            .await
            .unwrap();
        let shown = app
            .set_plugin_setting("uploader", "token", Some("hunter2".into()))
            .await
            .unwrap();

        assert_eq!(
            shown.settings[0].value.as_deref(),
            Some("https://up.example")
        );
        assert_eq!(
            shown.settings[1].value, None,
            "a secret never crosses to the window"
        );
        assert!(shown.settings[1].is_set);
        assert_eq!(
            store.plugin_secret("uploader", "token").unwrap().as_deref(),
            Some("hunter2")
        );
        let listed = serde_json::to_string(&app.list_plugins().unwrap()).unwrap();
        assert!(!listed.contains("hunter2"), "{listed}");

        app.remove_plugin("uploader").await.unwrap();
        assert_eq!(
            store.plugin_secret("uploader", "token").unwrap(),
            None,
            "a removed plugin's secret goes with it"
        );
    }

    #[tokio::test]
    async fn a_removed_plugin_is_gone_from_the_list() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let app = plugin_app(root.path());
        app.install_plugin(&author(root.path(), "greeter"))
            .await
            .unwrap();

        app.remove_plugin("greeter").await.unwrap();

        assert!(app.list_plugins().unwrap().is_empty());
        let error = app.remove_plugin("greeter").await.unwrap_err();
        assert!(error.contains("greeter"), "{error}");
    }

    /// Changing the library tells every running network, so three calls that
    /// used to touch nothing but files now await a send per network. A session
    /// whose inbox is full stalls them, which the type system has nothing to
    /// say about — holding the guard across the sends is the failure it does
    /// catch, because the future stops being `Send` and Tauri will not take it.
    ///
    /// Bounded, so a regression hangs this rather than the user's client.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn changing_the_library_answers_with_a_network_running() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let app = plugin_app(root.path());
        let id = app.save_network(dead_config("Libera.Chat")).await.unwrap();
        app.connect(&id).await.unwrap();

        let installed = timeout(
            Duration::from_secs(5),
            app.install_plugin(&author(root.path(), "greeter")),
        )
        .await
        .expect("installing answered")
        .unwrap();

        timeout(
            Duration::from_secs(5),
            app.set_plugin_grants("greeter", installed.requests.clone()),
        )
        .await
        .expect("granting answered")
        .unwrap();

        timeout(Duration::from_secs(5), app.remove_plugin("greeter"))
            .await
            .expect("removing answered")
            .unwrap();
    }

    /// A client whose plugin library could not be opened is still a client.
    #[tokio::test]
    async fn without_a_library_listing_plugins_says_so() {
        let app = app();

        let error = app.list_plugins().unwrap_err();

        assert!(error.contains("plugins folder"), "{error}");
    }

    /// Every handler that touches the network map or the archive, run at once
    /// against a live session. A guard held across a send would hang here.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_commands_do_not_deadlock() {
        let app = Arc::new(app());
        let id = app.save_network(dead_config("Libera.Chat")).await.unwrap();
        app.connect(&id).await.unwrap();

        let mut tasks = Vec::new();
        for n in 0..32 {
            let app = app.clone();
            let id = id.clone();
            tasks.push(tokio::spawn(async move {
                let target: TargetName = format!("#room{}", n % 4);
                app.store().set_draft(&id, &target, "typing").unwrap();
                app.store()
                    .load_history(&HistoryRequest {
                        network: id.clone(),
                        target: target.clone(),
                        before: None,
                        before_id: None,
                        limit: 50,
                    })
                    .unwrap();
                app.tell_if_connected(
                    &id,
                    SessionCommand::MarkRead {
                        target: target.clone(),
                    },
                )
                .await;
                let _: Vec<ircx_ipc::Member> = app
                    .ask(&id, |reply| SessionCommand::Members {
                        channel: target,
                        reply,
                    })
                    .await
                    .unwrap();
                app.snapshot().await.unwrap();
            }));
        }

        let finished = timeout(Duration::from_secs(20), async {
            for task in tasks {
                task.await.expect("a command task panicked");
            }
        })
        .await;

        assert!(finished.is_ok(), "commands did not all finish");
        app.shutdown().await;
    }
}
