use std::collections::{HashMap, HashSet, VecDeque};
#[cfg(feature = "dcc")]
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(feature = "calls")]
use ircx_ipc::Call;
use ircx_ipc::HistoryRequest;
#[cfg(feature = "dcc")]
use ircx_ipc::Transfer;
use ircx_ipc::{
    Channel, ChatMessage, CommandOutcome, ConnectionStatus, IrcxEvent, Member, Network, NetworkId,
    PageBackOutcome, Query, Severity, TargetName,
};
#[cfg(feature = "dcc")]
use ircx_net::dcc::{self, TransferError};
use ircx_net::{Backoff, BackoffPolicy, ConnectionConfig, LineSender, Transport, TransportEvent};
use ircx_plugin::{
    AnnotateRequest, ArrivedMessage, Failure, NotifyRequest, OutgoingRequest, PluginRuntime,
};
use ircx_store::{OpenTarget, Store, StsPolicy};
#[cfg(feature = "dcc")]
use tokio::sync::watch;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::{interval_at, Instant};
use tracing::warn;

use crate::archive::Archive;
use crate::plugins::{self, PluginCall, CONTEXT_MESSAGES, HOOK_STRIKES};
use crate::session::{Action, PageBack, Restored, SessionConfig, SessionState};
#[cfg(feature = "dcc")]
use crate::transfers::{TransferEndpoint, TransferJob};

#[cfg(feature = "calls")]
mod call;
mod context;
mod requests;
mod strikes;
#[cfg(feature = "dcc")]
mod transfer;
use self::strikes::{out, report_stopped, strike, strike_cleared, Hook, Strikes};
#[cfg(feature = "dcc")]
use self::transfer::run_transfer;

const COMMAND_QUEUE: usize = 64;

enum Control {
    Continue,
    Stop,
    Upgrade(u16),
    /// The connection is open and dead.
    Stalled(String),
}

fn unix_time() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or_default()
}

fn enforce_stored_sts(config: &mut SessionConfig, policy: StsPolicy) {
    config.port = policy.port.unwrap_or(config.port);
    config.tls = true;
    config.tls_verify = true;
}

const KEEPALIVE: Duration = Duration::from_secs(120);

/// How often calls are checked for a ring or an answer that ran out. A build
/// without calls has nothing to check and barely wakes for it.
const CALL_CLOCK: Duration = match cfg!(feature = "calls") {
    true => Duration::from_secs(1),
    false => Duration::from_secs(3600),
};

/// What the Tauri layer asks of a running network.
pub enum SessionCommand {
    Submit {
        target: TargetName,
        input: String,
        reply_to: Option<String>,
        reply: oneshot::Sender<CommandOutcome>,
    },
    Join {
        channel: String,
        key: Option<String>,
    },
    Part {
        channel: String,
        reason: Option<String>,
    },
    OpenQuery {
        nick: String,
        reply: oneshot::Sender<Query>,
    },
    CloseTarget {
        target: TargetName,
    },
    MarkRead {
        target: TargetName,
    },
    SetTyping {
        target: TargetName,
        active: bool,
    },
    /// Ask the server about somebody, for a panel rather than for the server
    /// tab.
    LookUp {
        nick: String,
    },
    /// `message` is the server `msgid` being reacted to; `active` is false to
    /// take the reaction back.
    React {
        target: TargetName,
        message: String,
        emoji: String,
        active: bool,
    },
    Raw {
        line: String,
    },
    /// The window saying whether the reader is still at it.
    IdleChanged {
        idle: bool,
    },
    RegisterAccount {
        account: String,
        password: String,
        email: String,
        reply: oneshot::Sender<Result<(), String>>,
    },
    Members {
        channel: TargetName,
        reply: oneshot::Sender<Vec<Member>>,
    },
    /// A reader has run out of archive and wants what is behind it.
    PageBack {
        target: TargetName,
        from: String,
        msgid: Option<String>,
        /// What the reader calls this ask.
        ask: String,
        reply: oneshot::Sender<PageBackOutcome>,
    },
    Snapshot {
        reply: oneshot::Sender<(Network, Vec<Channel>, Vec<Query>)>,
    },
    /// A rule raised a message in this conversation.
    Raised {
        target: TargetName,
    },
    /// A hook failed often enough that the host stopped calling it.
    PluginStopped {
        text: String,
        detail: Option<String>,
    },
    /// This plugin's library entry was installed, granted or removed.
    PluginChanged {
        plugin: String,
    },
    /// The user pressed one of a plugin's buttons in `target`.
    PressAction {
        target: TargetName,
        plugin: String,
        action: String,
        files: Vec<PathBuf>,
        reply: oneshot::Sender<CommandOutcome>,
    },
    /// A request a plugin started has finished, from the task that sent it.
    PluginRequestDone {
        id: u64,
        result: Result<ircx_plugin::PluginResponse, String>,
    },
    /// The user pressed Cancel on a plugin's request.
    CancelPluginRequest {
        id: u64,
    },
    /// The reader changed the words that raise a conversation beside their
    /// nick.
    HighlightWordsChanged {
        words: Vec<String>,
    },
    /// The reader changed whose lines never raise them.
    HushedNicksChanged {
        nicks: Vec<String>,
    },
    /// The reader muted or unmuted something on this network.
    MutedChanged {
        muted: Vec<TargetName>,
    },
    /// The reader started or stopped ignoring somebody from the settings
    /// window.
    IgnoredChanged {
        ignored: Vec<String>,
    },
    WatchedChanged {
        watched: Vec<String>,
    },
    /// Offer a file to somebody.
    #[cfg(feature = "dcc")]
    OfferFile {
        nick: String,
        path: PathBuf,
        /// The name the file travels under, which is not the path.
        file: String,
        size: u64,
        ports: Option<(u16, u16)>,
        address: IpAddr,
        passive: bool,
        reply: oneshot::Sender<Result<Transfer, String>>,
    },
    /// Take an offer.
    #[cfg(feature = "dcc")]
    AcceptTransfer {
        id: String,
        path: PathBuf,
        resume_from: u64,
        ports: Option<(u16, u16)>,
        address: IpAddr,
        reply: oneshot::Sender<Result<(), String>>,
    },
    #[cfg(feature = "dcc")]
    DeclineTransfer {
        id: String,
    },
    #[cfg(feature = "dcc")]
    CancelTransfer {
        id: String,
    },
    #[cfg(feature = "dcc")]
    Transfers {
        reply: oneshot::Sender<Vec<Transfer>>,
    },
    /// A job opened a port.
    #[cfg(feature = "dcc")]
    TransferListening {
        id: String,
        port: u16,
    },
    #[cfg(feature = "dcc")]
    TransferProgress {
        id: String,
        at: u64,
    },
    #[cfg(feature = "dcc")]
    TransferFinished {
        id: String,
        at: u64,
        /// `None` where the whole file moved.
        failure: Option<String>,
    },
    /// Ring somebody.
    #[cfg(feature = "calls")]
    StartCall {
        nick: String,
        video: bool,
        reply: oneshot::Sender<Result<Call, String>>,
    },
    /// Answer a call that is ringing here.
    #[cfg(feature = "calls")]
    AcceptCall {
        id: String,
        video: bool,
        reply: oneshot::Sender<Result<(), String>>,
    },
    #[cfg(feature = "calls")]
    DeclineCall {
        id: String,
    },
    #[cfg(feature = "calls")]
    HangUp {
        id: String,
    },
    #[cfg(feature = "calls")]
    HoldCall {
        id: String,
        held: bool,
    },
    #[cfg(feature = "calls")]
    Calls {
        reply: oneshot::Sender<Vec<Call>>,
    },
    /// The media gathered this end's handshake.
    #[cfg(feature = "calls")]
    CallHandshake {
        id: String,
        handshake: String,
    },
    #[cfg(feature = "calls")]
    CallConnected {
        id: String,
    },
    #[cfg(feature = "calls")]
    CallFailed {
        id: String,
        /// A sentence for the user when the trouble was on this side.
        problem: Option<String>,
    },
    #[cfg(feature = "calls")]
    SetCallMuted {
        id: String,
        muted: bool,
    },
    #[cfg(feature = "calls")]
    SetCallCamera {
        id: String,
        on: bool,
    },
    /// A call's camera would not open.
    #[cfg(feature = "calls")]
    CallCameraFailed {
        id: String,
        problem: String,
    },
    Disconnect {
        reason: Option<String>,
    },
}

pub struct NetworkHandle {
    network: NetworkId,
    commands: mpsc::Sender<SessionCommand>,
    task: JoinHandle<()>,
    archive: Archive,
}

impl NetworkHandle {
    pub fn network(&self) -> &NetworkId {
        &self.network
    }

    pub fn commands(&self) -> mpsc::Sender<SessionCommand> {
        self.commands.clone()
    }

    /// A handle on this network's archive writer that outlives the session.
    pub fn writes(&self) -> ArchiveWrites {
        ArchiveWrites {
            archive: self.archive.clone(),
        }
    }

    pub async fn shutdown(self, reason: Option<String>) {
        let _ = self
            .commands
            .send(SessionCommand::Disconnect { reason })
            .await;
        drop(self.commands);
        let _ = self.task.await;
    }
}

/// The one question the app may ask a network's archive from outside: whether
/// everything queued so far is on disk.
pub struct ArchiveWrites {
    archive: Archive,
}

impl ArchiveWrites {
    /// Resolves once every write asked for before this call is written.
    pub async fn drained(&self) {
        self.archive.drained().await;
    }
}

/// Runs one network.
pub fn spawn_network(
    config: SessionConfig,
    store: Arc<Store>,
    events: mpsc::Sender<IrcxEvent>,
) -> NetworkHandle {
    spawn_network_with_plugins(config, store, events, None)
}

/// The same, with plugins.
pub fn spawn_network_with_plugins(
    config: SessionConfig,
    store: Arc<Store>,
    events: mpsc::Sender<IrcxEvent>,
    plugins: Option<Arc<PluginRuntime>>,
) -> NetworkHandle {
    let (commands, inbox) = mpsc::channel(COMMAND_QUEUE);
    let network = config.network.clone();
    let session = commands.downgrade();
    // Opened here rather than in the task, so the handle keeps a way to wait
    // for the writes of a session that is gone or stuck.
    let archive = Archive::open(Arc::clone(&store));
    let task = tokio::spawn(supervise(
        config,
        store,
        events,
        inbox,
        plugins,
        session,
        archive.clone(),
    ));
    NetworkHandle {
        network,
        commands,
        task,
        archive,
    }
}

/// A bug that panics one network's connection leaves the others running and
/// tells the user which one stopped, rather than taking the process with it.
async fn supervise(
    config: SessionConfig,
    store: Arc<Store>,
    events: mpsc::Sender<IrcxEvent>,
    inbox: mpsc::Receiver<SessionCommand>,
    plugins: Option<Arc<PluginRuntime>>,
    session: mpsc::WeakSender<SessionCommand>,
    archive: Archive,
) {
    let network = config.network.clone();
    let name = config.name.clone();
    let outcome = tokio::spawn(run(
        config,
        store,
        events.clone(),
        inbox,
        plugins,
        session,
        archive,
    ))
    .await;

    if outcome.as_ref().is_err_and(|error| error.is_panic()) {
        let message = format!("The connection to {name} stopped unexpectedly");
        let _ = events
            .send(IrcxEvent::ConnectionChanged {
                network: network.clone(),
                status: ConnectionStatus::Failed {
                    message: message.clone(),
                },
            })
            .await;
        let _ = events
            .send(IrcxEvent::Notice {
                network: Some(network),
                severity: Severity::Error,
                text: message,
                detail: Some("Reconnect from the network list to try again".into()),
            })
            .await;
    }
}

async fn run(
    mut config: SessionConfig,
    store: Arc<Store>,
    events: mpsc::Sender<IrcxEvent>,
    inbox: mpsc::Receiver<SessionCommand>,
    plugins: Option<Arc<PluginRuntime>>,
    own_inbox: mpsc::WeakSender<SessionCommand>,
    archive: Archive,
) {
    match store.sts_policy(&config.host, unix_time()) {
        Ok(Some(policy)) => {
            enforce_stored_sts(&mut config, policy);
        }
        Ok(None) => {}
        Err(error) => warn!(%error, host = %config.host, "could not read the STS policy"),
    }
    let endpoint = (
        config.host.clone(),
        config.port,
        config.tls,
        config.tls_verify,
    );
    let socks5_proxy = config.socks5_proxy.clone();
    // Beside the tuple rather than in it: a fifth field read as `endpoint.4`
    // says nothing about what it is.
    let client_certificate = config.client_certificate.clone().map(PathBuf::from);
    let session = SessionState::new(config);
    let context = Context {
        waiting: Arc::new(Waiting::default()),
        network: session.network_id().clone(),
        archive,
        store,
        events,
        plugins,
        strikes: Arc::default(),
        own_inbox,
        page_backs: Mutex::default(),
        #[cfg(feature = "dcc")]
        transfers: Mutex::default(),
        #[cfg(feature = "calls")]
        calls: Mutex::default(),
        requests: Mutex::default(),
    };

    drive(
        endpoint,
        socks5_proxy,
        client_certificate,
        session,
        inbox,
        &context,
    )
    .await;
    // A transfer belongs to the network it was arranged on.
    #[cfg(feature = "dcc")]
    for (_, running) in context.running_transfers().drain() {
        running.task.abort();
    }
    // For the same reason: a plugin's upload belongs to the conversation it
    // was pressed in, which has just closed.
    context.abandon_requests();
    // Every way out — a restore that could not be delivered, a connect that was
    // refused, the inbox closing.
    context.archive.drained().await;
}

/// A session's whole life between construction and the final drain: connect,
/// read, reconnect, until told to stop for good.
async fn drive(
    mut endpoint: (String, u16, bool, bool),
    socks5_proxy: Option<String>,
    client_certificate: Option<PathBuf>,
    mut session: SessionState,
    mut inbox: mpsc::Receiver<SessionCommand>,
    context: &Context,
) {
    let mut backoff = Backoff::new(BackoffPolicy::default());
    // A list that cannot be read leaves the nick as the whole rule, which is
    // what it was before anybody added a word.
    match context.store.highlight_words() {
        Ok(words) => session.set_highlight_words(words),
        Err(error) => warn!(%error, "could not read the words that raise a conversation"),
    }
    // A list that cannot be read hushes nobody, which is louder than the reader
    // asked for rather than quieter.
    match context.store.hushed_nicks() {
        Ok(nicks) => session.set_hushed_nicks(nicks),
        Err(error) => warn!(%error, "could not read whose lines never raise a conversation"),
    }
    // Before the first message rather than after it.
    match context.store.muted_targets(&context.network) {
        // Nothing is drawn yet, so the actions this returns describe channels
        // no window has heard of.
        Ok(muted) => {
            session.set_muted(muted);
        }
        Err(error) => warn!(%error, "could not read what is muted on this network"),
    }
    // An ignore that cannot be read leaves the person audible, which is the
    // state they were in before anybody ignored them.
    match context.store.ignored_nicks(&context.network) {
        Ok(ignored) => {
            session.set_ignored(ignored);
        }
        Err(error) => warn!(%error, "could not read who is ignored on this network"),
    }
    match context.store.watched_nicks(&context.network) {
        Ok(watched) => session.set_watched(watched),
        Err(error) => warn!(%error, "could not read who is watched on this network"),
    }
    let remembered = match context.store.open_targets(&context.network) {
        Ok(targets) => targets,
        Err(error) => {
            warn!(%error, "could not read the conversations that were open");
            Vec::new()
        }
    };
    // Where each one's record left off, which is what makes the difference
    // between coming back to a conversation and meeting one.
    let keys = context
        .store
        .channel_keys(&context.network)
        .unwrap_or_else(|error| {
            warn!(%error, "could not read the keys channels were joined with");
            Vec::new()
        });
    let remembered: Vec<Restored> = remembered
        .into_iter()
        .map(|target| {
            let newest = context
                .store
                .newest_timestamp(&context.network, target.name())
                .unwrap_or_else(|error| {
                    warn!(%error, "could not read where a conversation left off");
                    None
                });
            let key = match &target {
                OpenTarget::Channel(name) => keys
                    .iter()
                    .find(|(channel, _)| channel.eq_ignore_ascii_case(name))
                    .map(|(_, key)| key.clone()),
                OpenTarget::Query(_) => None,
            };
            Restored {
                target,
                newest,
                key,
            }
        })
        .collect();
    let actions = session.restore(remembered);
    if matches!(context.deliver(actions, None).await, Control::Stop) {
        return;
    }

    loop {
        let actions = session.on_connecting();
        if matches!(context.deliver(actions, None).await, Control::Stop) {
            return;
        }

        let attempt = Transport::connect(ConnectionConfig {
            host: endpoint.0.clone(),
            port: endpoint.1,
            tls: endpoint.2,
            tls_verify: endpoint.3,
            socks5_proxy: socks5_proxy.clone(),
            client_certificate: client_certificate.clone(),
            ..ConnectionConfig::default()
        })
        .await;
        let (transport, mut incoming) = match attempt {
            Ok(connected) => connected,
            Err(error) => {
                let actions = session.on_disconnected(&error.to_string());
                if matches!(context.deliver(actions, None).await, Control::Stop) {
                    return;
                }
                if !wait_to_retry(&mut backoff, &mut session, context, &mut inbox).await {
                    return;
                }
                continue;
            }
        };

        backoff.record_connected();
        let sender = transport.sender();
        let mut written = transport.written();
        let mut keepalive = interval_at(Instant::now() + KEEPALIVE, KEEPALIVE);
        let mut call_clock = interval_at(Instant::now() + CALL_CLOCK, CALL_CLOCK);
        let mut stop = false;
        let mut upgraded = false;
        let mut reason = String::from("the connection ended");

        loop {
            let actions = tokio::select! {
                event = incoming.recv() => match event {
                    Some(TransportEvent::Connected { tls_info }) => session.on_connected(tls_info),
                    Some(TransportEvent::Line(line)) => session.on_line(&line),
                    Some(TransportEvent::Disconnected { reason: why }) => {
                        reason = why.to_string();
                        break;
                    }
                    None => break,
                },
                command = inbox.recv() => match command {
                    Some(command) => apply(command, &mut session, context).await,
                    None => { stop = true; break }
                },
                // The writer ends with the connection, so a closed mark is the
                // socket going and the `Disconnected` event is what explains it.
                moved = written.changed() => match moved {
                    Ok(()) => {
                        let mark = *written.borrow_and_update();
                        session.on_written(mark)
                    }
                    Err(_) => break,
                },
                _ = keepalive.tick() => session.keepalive(),
                _ = call_clock.tick() => expire_calls(&mut session),
            };

            match context.deliver(actions, Some(&sender)).await {
                Control::Continue => {}
                Control::Stop => {
                    stop = true;
                    break;
                }
                Control::Stalled(why) => {
                    reason = why;
                    break;
                }
                Control::Upgrade(port) => {
                    endpoint.1 = port;
                    endpoint.2 = true;
                    endpoint.3 = true;
                    session.enforce_sts(port);
                    upgraded = true;
                    break;
                }
            }
        }

        drop(transport);
        // Before `on_disconnected` on purpose: a session that has stopped is
        // a session whose last messages have to be down before it says so.
        context.archive.drained().await;
        if upgraded {
            continue;
        }
        // A session that stopped because it was asked to still has to say so.
        let actions = session.on_disconnected(if stop {
            "you asked to disconnect"
        } else {
            &reason
        });
        let control = context.deliver(actions, None).await;
        if stop || matches!(control, Control::Stop) {
            return;
        }
        if !wait_to_retry(&mut backoff, &mut session, context, &mut inbox).await {
            return;
        }
    }
}

#[cfg(feature = "calls")]
fn expire_calls(session: &mut SessionState) -> Vec<Action> {
    session.expire_calls(std::time::Instant::now())
}

#[cfg(not(feature = "calls"))]
fn expire_calls(_: &mut SessionState) -> Vec<Action> {
    Vec::new()
}

/// Counts down to the next attempt while still answering the UI, so a user can
/// give up on a network that is refusing connections.
async fn wait_to_retry(
    backoff: &mut Backoff,
    session: &mut SessionState,
    context: &Context,
    inbox: &mut mpsc::Receiver<SessionCommand>,
) -> bool {
    let delay = backoff.next_delay();
    let actions = session.on_reconnect_wait(delay.as_secs().min(u64::from(u32::MAX)) as u32);
    if matches!(context.deliver(actions, None).await, Control::Stop) {
        return false;
    }

    let deadline = Instant::now() + delay;
    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => return true,
            command = inbox.recv() => match command {
                Some(command) => {
                    let actions = apply(command, session, context).await;
                    if matches!(context.deliver(actions, None).await, Control::Stop) {
                        return false;
                    }
                }
                None => return false,
            },
        }
    }
}

async fn apply(
    command: SessionCommand,
    session: &mut SessionState,
    context: &Context,
) -> Vec<Action> {
    match command {
        SessionCommand::Submit {
            target,
            input,
            reply_to,
            reply,
        } => {
            if let Some(call) = context.plugin_call(session, &target, &input).await {
                let (outcome, actions) = context.run_plugin(session, call).await;
                let _ = reply.send(outcome);
                return actions;
            }
            let (outcome, actions) = match context.transform_line(session, &target, &input).await {
                Some(Ok(line)) => session.submit_line(&line, reply_to.as_deref()),
                Some(Err(reason)) => (CommandOutcome::Rejected(reason), Vec::new()),
                None => session.submit(&target, &input, reply_to.as_deref()),
            };
            if let CommandOutcome::Sent(message) = &outcome {
                context
                    .persist(std::slice::from_ref(message.as_ref()))
                    .await;
            }
            let _ = reply.send(outcome);
            actions
        }
        SessionCommand::Join { channel, key } => session.join(&channel, key.as_deref()),
        SessionCommand::Part { channel, reason } => session.part(&channel, reason.as_deref()),
        SessionCommand::OpenQuery { nick, reply } => {
            let (query, actions) = session.open_query(&nick);
            let _ = reply.send(query);
            actions
        }
        SessionCommand::CloseTarget { target } => session.close_target(&target),
        SessionCommand::MarkRead { target } => session.mark_read(&target),
        SessionCommand::SetTyping { target, active } => session.set_typing(&target, active),
        SessionCommand::LookUp { nick } => session.look_up(&nick),
        SessionCommand::React {
            target,
            message,
            emoji,
            active,
        } => session.react(&target, &message, &emoji, active),
        SessionCommand::Raw { line } => session.raw(&line),
        #[cfg(feature = "dcc")]
        SessionCommand::OfferFile {
            nick,
            path,
            file,
            size,
            ports,
            address,
            passive,
            reply,
        } => {
            let (offered, actions) =
                session.offer_file(&nick, path, file, size, ports, address, passive);
            let _ = reply.send(offered);
            actions
        }
        #[cfg(feature = "dcc")]
        SessionCommand::AcceptTransfer {
            id,
            path,
            resume_from,
            ports,
            address,
            reply,
        } => {
            let (accepted, actions) =
                session.accept_transfer(&id, path, resume_from, ports, address);
            let _ = reply.send(accepted);
            actions
        }
        #[cfg(feature = "dcc")]
        SessionCommand::DeclineTransfer { id } => session.decline_transfer(&id),
        #[cfg(feature = "dcc")]
        SessionCommand::CancelTransfer { id } => session.cancel_transfer(&id),
        #[cfg(feature = "dcc")]
        SessionCommand::Transfers { reply } => {
            let _ = reply.send(session.transfers());
            Vec::new()
        }
        #[cfg(feature = "dcc")]
        SessionCommand::TransferListening { id, port } => session.transfer_listening(&id, port),
        #[cfg(feature = "dcc")]
        SessionCommand::TransferProgress { id, at } => session.transfer_progress(&id, at),
        #[cfg(feature = "dcc")]
        SessionCommand::TransferFinished { id, at, failure } => {
            context.forget_transfer(&id);
            session.transfer_finished(&id, at, failure)
        }
        #[cfg(feature = "calls")]
        SessionCommand::StartCall { nick, video, reply } => {
            let (started, actions) = session.start_call(&nick, video);
            let _ = reply.send(started);
            actions
        }
        #[cfg(feature = "calls")]
        SessionCommand::AcceptCall { id, video, reply } => {
            let (accepted, actions) = session.accept_call(&id, video);
            let _ = reply.send(accepted);
            actions
        }
        #[cfg(feature = "calls")]
        SessionCommand::DeclineCall { id } => session.decline_call(&id),
        #[cfg(feature = "calls")]
        SessionCommand::HangUp { id } => session.hang_up(&id),
        #[cfg(feature = "calls")]
        SessionCommand::HoldCall { id, held } => session.hold_call(&id, held),
        #[cfg(feature = "calls")]
        SessionCommand::Calls { reply } => {
            let _ = reply.send(session.calls());
            Vec::new()
        }
        #[cfg(feature = "calls")]
        SessionCommand::CallHandshake { id, handshake } => session.call_handshake(&id, &handshake),
        #[cfg(feature = "calls")]
        SessionCommand::CallConnected { id } => session.call_connected(&id),
        #[cfg(feature = "calls")]
        SessionCommand::CallFailed { id, problem } => session.call_failed(&id, problem),
        #[cfg(feature = "calls")]
        SessionCommand::SetCallMuted { id, muted } => session.set_call_muted(&id, muted),
        #[cfg(feature = "calls")]
        SessionCommand::SetCallCamera { id, on } => session.set_call_camera(&id, on),
        #[cfg(feature = "calls")]
        SessionCommand::CallCameraFailed { id, problem } => {
            session.call_camera_failed(&id, &problem)
        }
        SessionCommand::RegisterAccount {
            account,
            password,
            email,
            reply,
        } => match session.register_account(&account, &password, &email) {
            Ok(actions) => {
                let _ = reply.send(Ok(()));
                actions
            }
            Err(error) => {
                let _ = reply.send(Err(error));
                Vec::new()
            }
        },
        SessionCommand::Members { channel, reply } => {
            let _ = reply.send(session.members(&channel));
            Vec::new()
        }
        SessionCommand::PageBack {
            target,
            from,
            msgid,
            ask,
            reply,
        } => {
            let (asked, actions) = session.page_back(&target, &from, msgid.as_deref(), ask);
            match asked {
                PageBack::Asked(label) => {
                    context.waiting_readers().insert(label, reply);
                }
                // Nothing went out, so nothing will answer.
                PageBack::Refused => {
                    let _ = reply.send(PageBackOutcome::End);
                }
                // Nothing went out because the conversation's first page is
                // already on its way and is what the reader is asking for.
                PageBack::Deferred => {
                    let _ = reply.send(PageBackOutcome::Deferred);
                }
            }
            actions
        }
        SessionCommand::Snapshot { reply } => {
            let _ = reply.send((session.snapshot(), session.channels(), session.queries()));
            Vec::new()
        }
        SessionCommand::Raised { target } => session.raise(&target),
        SessionCommand::PluginStopped { text, detail } => session.plugin_stopped(text, detail),
        SessionCommand::PluginChanged { plugin } => {
            // Both hooks, because the user repairing a plugin is repairing the
            // plugin: which of its two hooks was the broken one is not
            // something they were ever shown.
            strike_cleared(&context.strikes, Hook::Annotate, &plugin);
            strike_cleared(&context.strikes, Hook::Notify, &plugin);
            Vec::new()
        }
        SessionCommand::PressAction {
            target,
            plugin,
            action,
            files,
            reply,
        } => {
            let (outcome, actions) = context
                .press_action(session, &target, &plugin, &action, files)
                .await;
            let _ = reply.send(outcome);
            actions
        }
        SessionCommand::PluginRequestDone { id, result } => {
            context.request_finished(session, id, result).await
        }
        SessionCommand::CancelPluginRequest { id } => context.cancel_request(session, id).await,
        SessionCommand::IdleChanged { idle } => session.on_idle(idle),
        SessionCommand::HighlightWordsChanged { words } => {
            session.set_highlight_words(words);
            Vec::new()
        }
        SessionCommand::HushedNicksChanged { nicks } => {
            session.set_hushed_nicks(nicks);
            Vec::new()
        }
        SessionCommand::MutedChanged { muted } => session.set_muted(muted),
        SessionCommand::IgnoredChanged { ignored } => session.set_ignored(ignored),
        SessionCommand::WatchedChanged { watched } => {
            session.set_watched(watched);
            Vec::new()
        }
        SessionCommand::Disconnect { reason } => session.quit(reason.as_deref()),
    }
}

struct Context {
    network: NetworkId,
    store: Arc<Store>,
    events: mpsc::Sender<IrcxEvent>,
    /// `None` when no runtime was given, which is the whole of what a launch
    /// with no plugins costs on this path.
    plugins: Option<Arc<PluginRuntime>>,
    /// Consecutive failed batches per plugin per hook.
    strikes: Arc<Strikes>,
    /// The session's own inbox, for the one thing that has to reach back into
    /// it: a rule raising a message after the badge was already counted.
    own_inbox: mpsc::WeakSender<SessionCommand>,
    /// Where every change to the archive goes.
    archive: Archive,
    /// Messages an annotator has not caught up with, and which conversations
    /// already have a worker on them.
    waiting: Arc<Waiting>,
    /// Readers waiting on a page of history from the server, by the label their
    /// request went out with.
    page_backs: Mutex<HashMap<String, oneshot::Sender<PageBackOutcome>>>,
    /// The file transfers with a task behind them.
    #[cfg(feature = "dcc")]
    transfers: Mutex<HashMap<String, RunningTransfer>>,
    /// Plugin requests with a task behind them, by id.
    requests: Mutex<HashMap<u64, requests::RunningRequest>>,
    /// Calls with media behind them, by id: what reaches each call's task.
    #[cfg(feature = "calls")]
    calls: Mutex<HashMap<String, mpsc::UnboundedSender<call::CallControl>>>,
}

#[cfg(feature = "dcc")]
struct RunningTransfer {
    task: JoinHandle<()>,
    /// Where a send starts.
    from: watch::Sender<u64>,
}

/// How late a hook may run and still be worth running.
const HOOK_PATIENCE: Duration = Duration::from_secs(10);

/// A backstop on the memory rather than on the lateness: ten seconds of a
/// flood is thousands of messages, and they are held as clones until their
/// turn.
const HOOK_WAITING: usize = 128;

/// What is queued for a hook, per conversation.
#[derive(Default)]
struct Waiting {
    inner: Mutex<WaitingInner>,
}

type Queue = (Hook, TargetName);

#[derive(Default)]
struct WaitingInner {
    arrivals: HashMap<Queue, VecDeque<(Instant, Vec<ArrivedMessage>)>>,
    /// Queues with a worker already draining them.
    draining: HashSet<Queue>,
    /// Messages a hook was never run for, so the log says how many rather than
    /// saying it per message.
    missed: HashMap<Queue, usize>,
}

#[cfg(test)]
mod tests {
    use super::strikes::stopped_text;
    use super::*;

    /// A broken annotator would report as often as the channel talks, so the
    /// first failure is the report and the rest are silence.
    #[test]
    fn an_annotator_is_dropped_only_after_failing_repeatedly() {
        let strikes = Mutex::new(HashMap::new());

        for _ in 0..HOOK_STRIKES - 1 {
            assert!(
                !strike(&strikes, Hook::Annotate, "units", None),
                "a plugin still being called has not stopped"
            );
        }
        assert!(
            out(&strikes, Hook::Annotate, "units") < HOOK_STRIKES,
            "one bad batch is a message the plugin did not expect"
        );

        assert!(strike(&strikes, Hook::Annotate, "units", None));
        assert_eq!(out(&strikes, Hook::Annotate, "units"), HOOK_STRIKES);
    }

    /// The hook is filtered out once it is dropped, so a later strike is a
    /// batch already in flight rather than a second failure.
    #[test]
    fn a_hook_stops_once_however_many_batches_were_in_flight() {
        let strikes = Mutex::new(HashMap::new());
        for _ in 0..HOOK_STRIKES {
            strike(&strikes, Hook::Notify, "deploys", None);
        }

        assert!(!strike(&strikes, Hook::Notify, "deploys", None));
        assert!(!strike(&strikes, Hook::Notify, "deploys", None));
    }

    /// The sentence has to name the plugin the user installed and what they
    /// have lost, or it is a status code with a name on it.
    #[test]
    fn what_stopped_says_which_plugin_and_what_it_was_doing() {
        let annotate = stopped_text(Hook::Annotate, "units");
        assert_eq!(
            annotate,
            "The units plugin failed 3 times in a row, so ircx stopped asking it to annotate \
             messages. Install it again from Plugins once it is fixed."
        );

        let notify = stopped_text(Hook::Notify, "deploys");
        assert!(notify.contains("deploys"));
        assert!(
            notify.contains("interrupting you"),
            "a rule that stopped is a different loss from a note that stopped: {notify}"
        );
    }

    /// Consecutive, not cumulative.
    #[test]
    fn a_batch_that_worked_clears_what_came_before_it() {
        let strikes = Mutex::new(HashMap::new());

        strike(&strikes, Hook::Annotate, "units", None);
        strike(&strikes, Hook::Annotate, "units", None);
        strike_cleared(&strikes, Hook::Annotate, "units");
        strike(&strikes, Hook::Annotate, "units", None);

        assert_eq!(out(&strikes, Hook::Annotate, "units"), 1);
    }

    #[test]
    fn one_annotators_failures_are_not_anothers() {
        let strikes = Mutex::new(HashMap::new());
        strike(&strikes, Hook::Annotate, "units", None);
        assert_eq!(out(&strikes, Hook::Annotate, "links"), 0);
    }

    /// The task holds the strikes and the session holds the console, so a drop
    /// that does not cross between them is a drop nobody hears about.
    #[tokio::test]
    async fn a_dropped_hook_reaches_the_session_that_can_say_so() {
        let (inbox, mut session) = mpsc::channel(1);
        report_stopped(
            &inbox.downgrade(),
            Hook::Notify,
            "deploys",
            Some("TypeError: t.split is not a function".into()),
        )
        .await;

        let Ok(SessionCommand::PluginStopped { text, detail }) = session.try_recv() else {
            panic!("the session was never told the rule stopped");
        };
        assert!(text.contains("deploys"), "{text}");
        assert_eq!(
            detail.as_deref(),
            Some("TypeError: t.split is not a function")
        );
    }

    /// A batch can still be in flight when its network is torn down.
    #[tokio::test]
    async fn a_drop_with_no_session_left_is_quiet_rather_than_fatal() {
        let (inbox, session) = mpsc::channel::<SessionCommand>(1);
        let weak = inbox.downgrade();
        drop(inbox);
        drop(session);

        report_stopped(&weak, Hook::Annotate, "units", None).await;
    }

    /// A plugin repaired and installed again is not the code that failed, so
    /// the strikes against it must not outlive it.
    #[tokio::test]
    async fn a_plugin_that_changed_is_asked_again() {
        let mut strikes = HashMap::new();
        for hook in [Hook::Annotate, Hook::Notify] {
            strikes.insert((hook, "units".to_owned()), HOOK_STRIKES);
        }
        let context = context(Mutex::new(strikes));
        let mut session = SessionState::new(config());

        let actions = apply(
            SessionCommand::PluginChanged {
                plugin: "units".into(),
            },
            &mut session,
            &context,
        )
        .await;

        assert!(actions.is_empty(), "nothing is said about a plugin working");
        assert_eq!(out(&context.strikes, Hook::Annotate, "units"), 0);
        assert_eq!(out(&context.strikes, Hook::Notify, "units"), 0);
    }

    /// Only the plugin that changed.
    #[tokio::test]
    async fn changing_one_plugin_does_not_revive_another() {
        let mut strikes = HashMap::new();
        strikes.insert((Hook::Annotate, "units".to_owned()), HOOK_STRIKES);
        strikes.insert((Hook::Annotate, "links".to_owned()), HOOK_STRIKES);
        let context = context(Mutex::new(strikes));
        let mut session = SessionState::new(config());

        apply(
            SessionCommand::PluginChanged {
                plugin: "units".into(),
            },
            &mut session,
            &context,
        )
        .await;

        assert_eq!(out(&context.strikes, Hook::Annotate, "units"), 0);
        assert_eq!(out(&context.strikes, Hook::Annotate, "links"), HOOK_STRIKES);
    }

    fn context(strikes: Strikes) -> Context {
        let (events, _held) = mpsc::channel(8);
        let (inbox, _also_held) = mpsc::channel(8);
        let store = Arc::new(Store::open_in_memory().expect("an in-memory archive"));
        Context {
            network: "test".into(),
            archive: Archive::open(Arc::clone(&store)),
            store,
            events,
            plugins: None,
            strikes: Arc::new(strikes),
            own_inbox: inbox.downgrade(),
            waiting: Arc::new(Waiting::default()),
            page_backs: Mutex::default(),
            #[cfg(feature = "dcc")]
            transfers: Mutex::default(),
            #[cfg(feature = "calls")]
            calls: Mutex::default(),
            requests: Mutex::default(),
        }
    }

    fn config() -> SessionConfig {
        SessionConfig {
            network: "test".into(),
            name: "Test".into(),
            host: "127.0.0.1".into(),
            port: 6667,
            tls: false,
            tls_verify: false,
            socks5_proxy: None,
            client_certificate: None,
            nick: "ircx".into(),
            alt_nicks: Vec::new(),
            username: "ircx".into(),
            realname: "ircx".into(),
            sasl: None,
            connect_commands: Vec::new(),
            autojoin: Vec::new(),
            quit_message: None,
            part_message: None,
            away_message: None,
        }
    }

    #[test]
    fn a_stored_sts_policy_overrides_an_insecure_network_config() {
        let mut config = config();
        enforce_stored_sts(
            &mut config,
            StsPolicy {
                port: Some(6697),
                expires_at: 2_000,
            },
        );

        assert_eq!(config.port, 6697);
        assert!(config.tls);
        assert!(config.tls_verify);
    }

    /// #328.
    mod holding_a_burst {
        use super::*;
        use ircx_ipc::{Delivery, EncryptionState, MessageKind, MessageSource, Sender};

        fn said(id: &str) -> ChatMessage {
            ChatMessage {
                id: id.into(),
                id_is_local: false,
                via: None,
                network: "test".into(),
                target: "#burst".into(),
                kind: MessageKind::Privmsg,
                sender: Sender {
                    nick: "nyx".into(),
                    user: None,
                    host: None,
                    account: None,
                    is_self: false,
                },
                timestamp: "2026-08-02T13:00:00.000Z".into(),
                timestamp_is_local: false,
                text: "hello".into(),
                tags: Vec::new(),
                reply_to: None,
                batch: None,
                delivery: Delivery::Pending,
                attachments: Vec::new(),
                encryption: EncryptionState::Plaintext,
                raw: String::new(),
                source: MessageSource::Live,
                raised_by: Vec::new(),
                redacted_by: None,
                annotations: Vec::new(),
                reactions: Vec::new(),
            }
        }

        fn archived(context: &Context) -> Vec<ChatMessage> {
            context
                .store
                .load_history(&HistoryRequest {
                    network: "test".into(),
                    target: "#burst".into(),
                    before: None,
                    before_id: None,
                    limit: 10_000,
                })
                .expect("read the archive")
        }

        /// What was handed over is down once the writer has been given the
        /// chance, and in the order it was handed over.
        #[tokio::test]
        async fn what_arrived_is_written_in_the_order_it_arrived() {
            let context = context(Strikes::default());
            for id in ["a", "b", "c"] {
                context.persist(&[said(id)]).await;
            }

            context.archive.drained().await;

            let held: Vec<String> = archived(&context).into_iter().map(|m| m.id).collect();
            assert_eq!(held, ["a", "b", "c"]);
        }

        /// A burst that never pauses used to be a list on this task, which a
        /// crash during one lost whole.
        #[tokio::test]
        async fn writes_a_long_burst_without_waiting_for_it_to_stop() {
            let context = context(Strikes::default());
            for i in 0..500 {
                context.persist(&[said(&format!("m{i}"))]).await;
            }

            context.archive.drained().await;

            assert_eq!(archived(&context).len(), 500);
        }

        /// `update_message` on a message the archive does not hold silently
        /// does nothing, so an echo arriving while its own message is still
        /// held would lose the delivery state it carries.
        #[tokio::test]
        async fn lets_an_echo_reach_a_message_still_held() {
            let context = context(Strikes::default());
            let mut settled = said("a");
            settled.delivery = Delivery::Delivered;

            context
                .deliver(
                    vec![
                        Action::Emit(Box::new(IrcxEvent::MessagesAppended {
                            network: "test".into(),
                            target: "#burst".into(),
                            messages: vec![said("a")],
                            answers: None,
                        })),
                        Action::Emit(Box::new(IrcxEvent::MessageUpdated {
                            message: Box::new(settled),
                        })),
                    ],
                    None,
                )
                .await;

            context.archive.drained().await;

            let held = archived(&context);
            assert_eq!(held.len(), 1);
            assert_eq!(held[0].delivery, Delivery::Delivered);
        }
    }

    /// One plugin can hold both hooks, and one of them failing says nothing
    /// about the other.
    #[test]
    fn one_hooks_failures_are_not_the_others() {
        let strikes = Mutex::new(HashMap::new());
        for _ in 0..HOOK_STRIKES {
            strike(&strikes, Hook::Notify, "deploys", None);
        }

        assert_eq!(out(&strikes, Hook::Notify, "deploys"), HOOK_STRIKES);
        assert_eq!(out(&strikes, Hook::Annotate, "deploys"), 0);
    }
}
