use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

#[cfg(feature = "calls")]
use ircx_core::CallSounds;
use ircx_core::{spawn_network, NetworkHandle, SessionCommand, SessionConfig};
#[cfg(feature = "calls")]
use ircx_ipc::Call;
#[cfg(feature = "dcc")]
use ircx_ipc::Transfer;
use ircx_ipc::{
    AppSnapshot, ConnectionStatus, IrcxEvent, Network, NetworkConfig, NetworkId, SaslStatus,
    Severity, TargetName,
};
use ircx_store::{OpenTarget, Store, StoreError};
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;
use tracing::warn;

mod networks;
mod settings;

/// How long a command waits for its network task before reporting the network
/// as unresponsive.
const REPLY_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a command whose answer is the server's may go unanswered before the
/// window stops waiting on it.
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
    /// How many messages the retention window took on this launch.
    pruned: Mutex<u64>,
    events: mpsc::Sender<IrcxEvent>,
    /// The lock is held only long enough to clone a command sender out or to
    /// swap a handle.
    networks: Mutex<HashMap<NetworkId, NetworkHandle>>,
    /// Whether the close button hides the window rather than ending the
    /// session.
    close_to_tray: AtomicBool,
    /// What the calls of every network sound like.
    #[cfg(feature = "calls")]
    sounds: CallSounds,
}

impl App {
    pub fn new(store: Arc<Store>, events: mpsc::Sender<IrcxEvent>) -> Self {
        // An unreadable preference is not a reason to refuse to start, and the
        // default it falls back to is the recoverable one either way.
        let close_to_tray = AtomicBool::new(store.close_to_tray().unwrap_or(true));
        Self {
            #[cfg(feature = "calls")]
            sounds: CallSounds::start(Arc::clone(&store)),
            store,
            pruned: Mutex::new(0),
            events,
            networks: Mutex::new(HashMap::new()),
            close_to_tray,
        }
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    #[cfg(feature = "calls")]
    pub fn sounds(&self) -> &CallSounds {
        &self.sounds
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
            last_lines: Vec::new(),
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

        // A preview that cannot be read leaves the row on one line; it is not
        // a reason to refuse the window everything else.
        let targets: Vec<(String, String)> = snapshot
            .channels
            .iter()
            .map(|channel| (channel.network.clone(), channel.name.clone()))
            .chain(
                snapshot
                    .queries
                    .iter()
                    .map(|query| (query.network.clone(), query.nick.clone())),
            )
            .collect();
        match self.store.last_lines(&targets) {
            Ok(lines) => snapshot.last_lines = lines,
            Err(error) => warn!(%error, "could not read the sidebar's last lines"),
        }

        Ok(snapshot)
    }

    /// Sends QUIT everywhere, gives the goodbyes a moment, and waits for the
    /// archive however long it needs.
    pub async fn shutdown(&self) {
        #[cfg(feature = "calls")]
        self.sounds.quit();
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
        // The grace bounds the goodbye, not the record.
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

#[cfg(test)]
mod tests {
    use super::*;
    use ircx_ipc::{HistoryRequest, TargetName};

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
        App::new(store(), events())
    }

    fn store() -> Arc<Store> {
        Arc::new(Store::open_in_memory().expect("in-memory store"))
    }

    fn events() -> mpsc::Sender<IrcxEvent> {
        let (events, mut inbox) = mpsc::channel(256);
        tokio::spawn(async move { while inbox.recv().await.is_some() {} });
        events
    }

    /// #491.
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
    /// the handle has already gone.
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

    /// The removal, whatever came before it.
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
        let app = App::new(store(), events);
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
        let app = App::new(store(), events);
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

    /// Every handler that touches the network map or the archive, run at once
    /// against a live session.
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
