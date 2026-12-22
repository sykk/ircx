//! Requests a plugin started, from the call that started them to the call that
//! tells the plugin how they ended.

use std::time::Instant;

use ircx_ipc::PluginRequestProgress;
use ircx_plugin::{CommandReply, PluginFailure, PluginRequest, PluginResponse};

use super::*;

/// How often progress reaches the window.
const PROGRESS_EVERY: Duration = Duration::from_millis(150);

/// A request with a task behind it.
pub(super) struct RunningRequest {
    task: JoinHandle<()>,
    plugin: String,
    target: TargetName,
    label: String,
}

impl Context {
    /// Starts whatever requests the reply carries, and hands the rest of it
    /// back to be applied.
    pub(super) fn start_requests(
        &self,
        plugin: &str,
        target: &str,
        answer: Result<CommandReply, PluginFailure>,
    ) -> Result<CommandReply, PluginFailure> {
        let mut reply = answer?;
        for request in std::mem::take(&mut reply.requests) {
            self.start_request(plugin, target, request);
        }
        Ok(reply)
    }

    fn start_request(&self, plugin: &str, target: &str, request: PluginRequest) {
        let id = request.id;
        let label = request.label.clone();
        let progress = PluginRequestProgress {
            id: id.to_string(),
            plugin: plugin.to_owned(),
            target: target.to_owned(),
            label: request.label.clone(),
            sent: 0,
            total: 0,
            done: false,
        };
        let task = tokio::spawn(run_request(
            self.network.clone(),
            request,
            progress,
            self.events.clone(),
            self.own_inbox.clone(),
        ));
        let running = RunningRequest {
            task,
            plugin: plugin.to_owned(),
            target: target.to_owned(),
            label,
        };
        lock(&self.requests).insert(id, running);
    }

    /// A request ended on its own.
    pub(super) async fn request_finished(
        &self,
        session: &mut SessionState,
        id: u64,
        result: Result<PluginResponse, String>,
    ) -> Vec<Action> {
        // Gone already if it was cancelled, which told the plugin itself.
        let Some(running) = lock(&self.requests).remove(&id) else {
            return Vec::new();
        };
        self.tell_plugin(session, running, id, result).await
    }

    /// The user pressed Cancel.
    pub(super) async fn cancel_request(&self, session: &mut SessionState, id: u64) -> Vec<Action> {
        let Some(running) = lock(&self.requests).remove(&id) else {
            return Vec::new();
        };
        running.task.abort();
        let ended = PluginRequestProgress {
            id: id.to_string(),
            plugin: running.plugin.clone(),
            target: running.target.clone(),
            label: running.label.clone(),
            sent: 0,
            total: 0,
            done: true,
        };
        let _ = self
            .events
            .send(IrcxEvent::PluginRequestUpdated {
                network: self.network.clone(),
                request: ended,
            })
            .await;
        self.tell_plugin(session, running, id, Err("cancelled".into()))
            .await
    }

    async fn tell_plugin(
        &self,
        session: &mut SessionState,
        running: RunningRequest,
        id: u64,
        result: Result<PluginResponse, String>,
    ) -> Vec<Action> {
        let Some(runtime) = self.plugins.clone() else {
            return Vec::new();
        };
        let answer = plugins::request_done(runtime, running.plugin.clone(), id, result).await;
        let answer = self.start_requests(&running.plugin, &running.target, answer);
        if let Err(failure) = &answer {
            warn!(plugin = %failure.plugin, %failure, "a plugin failed on a finished request");
        }
        let (outcome, mut actions) =
            session.apply_plugin_reply(&running.target, &running.plugin, answer);
        // Nobody is waiting on a reply here, so a failure is said in the
        // conversation instead of in the composer.
        if let CommandOutcome::Rejected(why) = outcome {
            actions.extend(session.plugin_stopped(why, None));
        }
        actions
    }

    /// Stops every request, for a session that is ending.
    pub(super) fn abandon_requests(&self) {
        for (_, running) in lock(&self.requests).drain() {
            running.task.abort();
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One request, sent, with progress to the window as it goes and its end back
/// to the session.
async fn run_request(
    network: NetworkId,
    request: PluginRequest,
    mut progress: PluginRequestProgress,
    events: mpsc::Sender<IrcxEvent>,
    inbox: mpsc::WeakSender<SessionCommand>,
) {
    let id = request.id;
    let (sending, policy) = plugins::request_for(&request);
    let _ = events
        .send(IrcxEvent::PluginRequestUpdated {
            network: network.clone(),
            request: progress.clone(),
        })
        .await;

    let mut last = Instant::now();
    let mut moving = progress.clone();
    let sent = ircx_net::http::request::send(&sending, &policy, |sent, total| {
        // Dropped rather than waited for when the window is behind: the next
        // one says more, and the request is not held up for a bar.
        if sent < total && last.elapsed() < PROGRESS_EVERY {
            return;
        }
        last = Instant::now();
        moving.sent = sent;
        moving.total = total;
        let _ = events.try_send(IrcxEvent::PluginRequestUpdated {
            network: network.clone(),
            request: moving.clone(),
        });
    })
    .await;

    progress.done = true;
    let _ = events
        .send(IrcxEvent::PluginRequestUpdated {
            network,
            request: progress,
        })
        .await;
    if let Some(inbox) = inbox.upgrade() {
        let _ = inbox
            .send(SessionCommand::PluginRequestDone {
                id,
                result: plugins::response_of(sent),
            })
            .await;
    }
}
