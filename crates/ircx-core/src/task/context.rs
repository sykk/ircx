//! What a connection's task does with what the session asks of it: plugin calls, notifications, archive writes, transfers.

use super::*;

impl Waiting {
    pub(super) fn lock(&self) -> std::sync::MutexGuard<'_, WaitingInner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Context {
    #[cfg(feature = "dcc")]
    pub(super) fn running_transfers(
        &self,
    ) -> std::sync::MutexGuard<'_, HashMap<String, RunningTransfer>> {
        self.transfers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    #[cfg(feature = "dcc")]
    pub(super) fn forget_transfer(&self, id: &str) {
        self.running_transfers().remove(id);
    }

    /// Puts a transfer on its own task.
    #[cfg(feature = "dcc")]
    pub(super) fn start_transfer(&self, job: TransferJob) {
        let id = job.id.clone();
        let (from, resumed) = watch::channel(job.from);
        let inbox = self.own_inbox.clone();
        let task = tokio::spawn(run_transfer(job, inbox, resumed));
        if let Some(replaced) = self
            .running_transfers()
            .insert(id, RunningTransfer { task, from })
        {
            replaced.task.abort();
        }
    }

    #[cfg(feature = "calls")]
    pub(super) fn running_calls(
        &self,
    ) -> std::sync::MutexGuard<'_, HashMap<String, mpsc::UnboundedSender<call::CallControl>>> {
        self.calls.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Puts a call's media on its own task.
    #[cfg(feature = "calls")]
    pub(super) fn start_call(&self, id: String, video: bool, camera: bool, remote: Option<String>) {
        let (control, commands) = mpsc::unbounded_channel();
        let inbox = self.own_inbox.clone();
        // Read when the call starts, so a change made during one waits for
        // the next.
        let mut settings = self.store.call_settings().unwrap_or_else(|error| {
            warn!(%error, "could not read the call settings; calling without them");
            ircx_ipc::CallSettings::default()
        });
        if let Some(turn) = settings.turn.as_mut() {
            turn.password = self.store.turn_password().unwrap_or_else(|error| {
                warn!(%error, "could not read the TURN password");
                None
            });
        }
        tokio::spawn(call::run_call(
            id.clone(),
            call::Media { video, camera },
            remote,
            settings,
            inbox,
            commands,
        ));
        self.running_calls().insert(id, control);
    }

    #[cfg(feature = "calls")]
    fn tell_call(&self, id: &str, control: call::CallControl) {
        if let Some(call) = self.running_calls().get(id) {
            let _ = call.send(control);
        }
    }

    pub(super) fn waiting_readers(
        &self,
    ) -> std::sync::MutexGuard<'_, HashMap<String, oneshot::Sender<PageBackOutcome>>> {
        self.page_backs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The plugin command this input names, with the conversation's recent
    /// messages attached if the plugin was granted them.
    pub(super) async fn plugin_call(
        &self,
        session: &SessionState,
        target: &str,
        input: &str,
    ) -> Option<PluginCall> {
        let runtime = self.plugins.as_ref()?;
        let call = session.plugin_command(runtime, target, input)?;
        if !call.wants_messages() {
            return Some(call);
        }
        let request = HistoryRequest {
            network: self.network.clone(),
            target: target.to_string(),
            before: None,
            before_id: None,
            limit: CONTEXT_MESSAGES,
        };
        // A plugin asking for the conversation is asking for what was said,
        // which includes whatever the writer has not reached yet.
        self.archive.drained().await;
        match self.store.load_history(&request) {
            Ok(messages) => Some(call.with_messages(messages)),
            Err(error) => {
                warn!(%error, "could not read the conversation for a plugin");
                Some(call)
            }
        }
    }

    /// `input` after the plugins granted `transform-outgoing` here have been
    /// through it, or why it is not to be sent.
    pub(super) async fn transform_line(
        &self,
        session: &SessionState,
        target: &str,
        input: &str,
    ) -> Option<Result<OutgoingRequest, String>> {
        let runtime = self.plugins.clone()?;
        let line = session.outgoing_line(target, input)?;
        let transformers = runtime.transformers(target);
        if transformers.is_empty() {
            return None;
        }
        Some(plugins::transform_line(runtime, transformers, line).await)
    }

    /// Waits for the plugin and applies what it produced.
    pub(super) async fn run_plugin(
        &self,
        session: &mut SessionState,
        call: PluginCall,
    ) -> (CommandOutcome, Vec<Action>) {
        let Some(runtime) = self.plugins.clone() else {
            return (CommandOutcome::Handled, Vec::new());
        };
        let answer = plugins::run_plugin(runtime, &call).await;
        let answer = self.start_requests(&call.route.plugin, &call.request.target, answer);
        if let Err(failure) = &answer {
            warn!(plugin = %failure.plugin, %failure, "a plugin command failed");
        }
        session.apply_plugin(&call, answer)
    }

    /// Runs a pressed action and applies what it produced, as a command is.
    pub(super) async fn press_action(
        &self,
        session: &mut SessionState,
        target: &str,
        plugin: &str,
        action: &str,
        files: Vec<PathBuf>,
    ) -> (CommandOutcome, Vec<Action>) {
        let Some(runtime) = self.plugins.clone() else {
            return (
                CommandOutcome::Rejected("plugins are not running in this window".into()),
                Vec::new(),
            );
        };
        let Some(request) = session.plugin_action(target, action, files) else {
            return (
                CommandOutcome::Rejected(
                    "this network is not connected yet, so the button has nothing to act on".into(),
                ),
                Vec::new(),
            );
        };
        let answer = plugins::press_action(runtime, plugin.to_owned(), request).await;
        let answer = self.start_requests(plugin, target, answer);
        if let Err(failure) = &answer {
            warn!(plugin = %failure.plugin, %failure, "a plugin action failed");
        }
        session.apply_plugin_reply(target, plugin, answer)
    }

    pub(super) async fn deliver(
        &self,
        actions: Vec<Action>,
        sender: Option<&LineSender>,
    ) -> Control {
        let mut control = Control::Continue;
        for action in actions {
            match action {
                Action::Send { line, ticket } => {
                    if let Some(sender) = sender {
                        if let Err(error) = sender.send(line, ticket).await {
                            warn!(%error, "could not queue an outgoing line");
                        }
                    }
                }
                Action::Emit(event) => {
                    // Only worth building when a runtime exists: a network
                    // given `None` never looks, and this is the per-batch path.
                    let arrived = match event.as_ref() {
                        IrcxEvent::MessagesAppended {
                            target, messages, ..
                        } if self.plugins.is_some() => {
                            Some((target.clone(), plugins::spoken(messages)))
                        }
                        _ => None,
                    };
                    match event.as_ref() {
                        IrcxEvent::MessagesAppended { messages, .. } => {
                            self.persist(messages).await
                        }
                        // The three below reach a row a message already left.
                        IrcxEvent::MessageUpdated { message } => self.update(message).await,
                        IrcxEvent::ReactionChanged {
                            message,
                            nick,
                            emoji,
                            active,
                            ..
                        } => self.record_reaction(message, nick, emoji, *active).await,
                        IrcxEvent::MessageRedacted { message, by, .. } => {
                            self.record_redaction(message, by).await
                        }
                        IrcxEvent::QueryRenamed { from, to, .. } => {
                            self.move_draft(from, to).await;
                            self.move_muted(from, to).await;
                        }
                        _ => {}
                    }
                    if self.events.send(*event).await.is_err() {
                        control = Control::Stop;
                    }
                    // After the send, which is what makes the message drawn
                    // before any annotator runs.
                    if let Some((target, messages)) = arrived {
                        // A note is written against the row its message left,
                        // and the annotator's write goes through the same queue
                        // behind that row's insert, so it finds it there.
                        self.annotate(target, messages);
                    }
                }
                Action::Remember(target) => {
                    self.archive.remember(self.network.clone(), target).await;
                }
                Action::Forget(target) => {
                    self.archive.forget(self.network.clone(), target).await;
                }
                Action::Notify { target, messages } => self.notify(target, messages),
                Action::PagedBack { label, more } => {
                    if let Some(reply) = self.waiting_readers().remove(&label) {
                        let _ = reply.send(if more {
                            PageBackOutcome::More
                        } else {
                            PageBackOutcome::End
                        });
                    }
                }
                Action::StsPolicy {
                    host,
                    port,
                    duration,
                } => {
                    let result = if duration == 0 {
                        self.store.delete_sts_policy(&host)
                    } else {
                        let expires_at =
                            unix_time().saturating_add(i64::try_from(duration).unwrap_or(i64::MAX));
                        self.store.save_sts_policy(&host, port, expires_at)
                    };
                    if let Err(error) = result {
                        warn!(%error, %host, "could not store the STS policy");
                    }
                }
                Action::StsUpgrade { port } if !matches!(control, Control::Stop) => {
                    control = Control::Upgrade(port);
                }
                Action::StsUpgrade { .. } => {}
                Action::Stalled { reason } if !matches!(control, Control::Stop) => {
                    control = Control::Stalled(reason);
                }
                Action::Stalled { .. } => {}
                Action::Ignore { nick, ignored } => {
                    // The session already stopped listening; this is what makes
                    // the next launch start out not listening either.
                    if let Err(error) = self.store.set_ignored(&self.network, &nick, ignored) {
                        warn!(%error, %nick, "could not write an ignore down");
                    }
                }
                Action::ChannelKey { channel, key } => {
                    // A key that cannot be written down is a key this session
                    // still holds.
                    if let Err(error) =
                        self.store
                            .set_channel_key(&self.network, &channel, key.as_deref())
                    {
                        warn!(%error, %channel, "could not write a channel key down");
                    }
                }
                Action::Watch { nick, watched } => {
                    if let Err(error) = self.store.set_watched_nick(&self.network, &nick, watched) {
                        warn!(%error, %nick, "could not write a watched nick down");
                    }
                }
                Action::Realname { text } => {
                    if let Err(error) = self.store.set_network_realname(&self.network, &text) {
                        warn!(%error, "could not write the real name down");
                    }
                }
                #[cfg(feature = "dcc")]
                Action::RunTransfer(job) => self.start_transfer(*job),
                #[cfg(feature = "dcc")]
                Action::StopTransfer { id } => {
                    if let Some(running) = self.running_transfers().remove(&id) {
                        running.task.abort();
                    }
                }
                #[cfg(feature = "dcc")]
                Action::ResumeTransferAt { id, from } => {
                    if let Some(running) = self.running_transfers().get(&id) {
                        let _ = running.from.send(from);
                    }
                }
                #[cfg(feature = "calls")]
                Action::PrepareCall {
                    id,
                    video,
                    camera,
                    remote,
                } => self.start_call(id, video, camera, remote),
                #[cfg(feature = "calls")]
                Action::ConnectCall { id, remote } => {
                    self.tell_call(&id, call::CallControl::Complete(remote));
                }
                #[cfg(feature = "calls")]
                Action::HoldCall { id, held } => self.tell_call(&id, call::CallControl::Held(held)),
                #[cfg(feature = "calls")]
                Action::MuteCall { id, muted } => {
                    self.tell_call(&id, call::CallControl::Muted(muted));
                }
                #[cfg(feature = "calls")]
                Action::CameraCall { id, on } => self.tell_call(&id, call::CallControl::Camera(on)),
                // Dropping the sender ends the call's task, and with it the
                // connection and the sound devices.
                #[cfg(feature = "calls")]
                Action::EndCall { id } => {
                    self.running_calls().remove(&id);
                }
                Action::Close => control = Control::Stop,
            }
        }
        control
    }

    /// Hands a batch to every annotator that reaches this conversation.
    pub(super) fn annotate(&self, target: TargetName, messages: Vec<ArrivedMessage>) {
        if messages.is_empty() {
            return;
        }
        if self.plugins.is_none() {
            return;
        }
        if self.queue(Hook::Annotate, &target, messages) {
            self.drain_annotations(target);
        }
    }

    /// Puts an arrival in a hook's queue, and says whether the caller has to
    /// start a worker for it.
    pub(super) fn queue(
        &self,
        hook: Hook,
        target: &TargetName,
        messages: Vec<ArrivedMessage>,
    ) -> bool {
        let key = (hook, target.clone());
        let mut waiting = self.waiting.lock();
        let queue = waiting.arrivals.entry(key.clone()).or_default();
        queue.push_back((Instant::now(), messages));
        let mut dropped = 0;
        while queue.len() > HOOK_WAITING {
            dropped += queue.pop_front().map_or(0, |(_, messages)| messages.len());
        }
        if dropped > 0 {
            *waiting.missed.entry(key.clone()).or_default() += dropped;
        }
        waiting.draining.insert(key)
    }

    /// The next arrival for a hook, or `None` once there is nothing left —
    /// which is also when the worker stands down.
    pub(super) fn next_arrival(
        waiting: &Arc<Waiting>,
        hook: Hook,
        target: &TargetName,
    ) -> Option<Vec<ArrivedMessage>> {
        let key = (hook, target.clone());
        loop {
            let mut held = waiting.lock();
            let Some(queue) = held.arrivals.get_mut(&key) else {
                // Standing down inside the same lock the next arrival takes is
                // what stops one slipping between the check and the release
                // with nobody to run it.
                held.draining.remove(&key);
                return None;
            };
            let Some((arrived, messages)) = queue.pop_front() else {
                held.arrivals.remove(&key);
                held.draining.remove(&key);
                return None;
            };
            if arrived.elapsed() > HOOK_PATIENCE {
                *held.missed.entry(key.clone()).or_default() += messages.len();
                continue;
            }
            return Some(messages);
        }
    }

    /// What a hook never got to, said once at the end of a drain rather than
    /// per message.
    pub(super) fn report_missed(waiting: &Arc<Waiting>, hook: Hook, target: &TargetName) {
        let missed = {
            let mut held = waiting.lock();
            held.missed.remove(&(hook, target.clone())).unwrap_or(0)
        };
        if missed > 0 {
            warn!(
                %target,
                hook = hook.doing(),
                missed,
                "a plugin fell far enough behind that messages were passed over"
            );
        }
    }

    /// Runs every annotator over whatever has piled up, until nothing has.
    pub(super) fn drain_annotations(&self, target: TargetName) {
        let Some(runtime) = self.plugins.clone() else {
            return;
        };
        let strikes = Arc::clone(&self.strikes);
        let events = self.events.clone();
        let network = self.network.clone();
        let archive = self.archive.clone();
        let own_inbox = self.own_inbox.clone();
        let waiting_for = Arc::clone(&self.waiting);
        tokio::spawn(async move {
            loop {
                let Some(messages) = Self::next_arrival(&waiting_for, Hook::Annotate, &target)
                else {
                    Self::report_missed(&waiting_for, Hook::Annotate, &target);
                    return;
                };

                // Read each round rather than once: a plugin struck out while
                // this was working stops being asked.
                let annotators: Vec<_> = runtime
                    .annotators(&target)
                    .into_iter()
                    .filter(|annotator| {
                        out(&strikes, Hook::Annotate, &annotator.plugin) < HOOK_STRIKES
                    })
                    .collect();

                for annotator in annotators {
                    let request = AnnotateRequest {
                        target: target.clone(),
                        messages: messages.clone(),
                    };
                    let running = Arc::clone(&runtime);
                    let plugin = annotator.plugin.clone();
                    let ran =
                        tokio::task::spawn_blocking(move || running.annotate(&annotator, request))
                            .await;

                    let reply = match ran {
                        Ok(Ok(reply)) => reply,
                        Ok(Err(failure)) => {
                            if strike(&strikes, Hook::Annotate, &plugin, Some(&failure.failure)) {
                                let why = failure.failure.to_string();
                                report_stopped(&own_inbox, Hook::Annotate, &plugin, Some(why))
                                    .await;
                            }
                            continue;
                        }
                        Err(_) => {
                            if strike(&strikes, Hook::Annotate, &plugin, None) {
                                report_stopped(&own_inbox, Hook::Annotate, &plugin, None).await;
                            }
                            continue;
                        }
                    };
                    strike_cleared(&strikes, Hook::Annotate, &plugin);

                    for note in reply.notes {
                        // Written before it is sent, for the reason a reaction
                        // is.
                        archive
                            .annotation(
                                network.clone(),
                                note.message.clone(),
                                plugin.clone(),
                                note.text.clone(),
                            )
                            .await;
                        let event = IrcxEvent::MessageAnnotated {
                            network: network.clone(),
                            target: target.clone(),
                            message: note.message,
                            plugin: plugin.clone(),
                            text: note.text,
                        };
                        if events.send(event).await.is_err() {
                            return;
                        }
                    }
                }
            }
        });
    }

    /// Hands a batch to every notification rule that reaches this conversation,
    /// and raises what they name.
    pub(super) fn notify(&self, target: TargetName, messages: Vec<ArrivedMessage>) {
        if messages.is_empty() || self.plugins.is_none() {
            return;
        }
        if self.queue(Hook::Notify, &target, messages) {
            self.drain_notifications(target);
        }
    }

    /// Runs every rule over whatever has piled up, until nothing has.
    pub(super) fn drain_notifications(&self, target: TargetName) {
        let Some(runtime) = self.plugins.clone() else {
            return;
        };
        let strikes = Arc::clone(&self.strikes);
        let events = self.events.clone();
        let network = self.network.clone();
        let archive = self.archive.clone();
        let own_inbox = self.own_inbox.clone();
        let waiting_for = Arc::clone(&self.waiting);
        tokio::spawn(async move {
            loop {
                let Some(messages) = Self::next_arrival(&waiting_for, Hook::Notify, &target) else {
                    Self::report_missed(&waiting_for, Hook::Notify, &target);
                    return;
                };

                // Read each round rather than once: a rule struck out while this
                // was working stops being asked.
                let rules: Vec<_> = runtime
                    .notifiers(&target)
                    .into_iter()
                    .filter(|rule| out(&strikes, Hook::Notify, &rule.plugin) < HOOK_STRIKES)
                    .collect();

                // Two rules raising the same message is one raise.
                let mut already: HashSet<String> = HashSet::new();
                for rule in rules {
                    let request = NotifyRequest {
                        target: target.clone(),
                        messages: messages.clone(),
                    };
                    let running = Arc::clone(&runtime);
                    let plugin = rule.plugin.clone();
                    let ran =
                        tokio::task::spawn_blocking(move || running.notify(&rule, request)).await;

                    let reply = match ran {
                        Ok(Ok(reply)) => reply,
                        Ok(Err(failure)) => {
                            if strike(&strikes, Hook::Notify, &plugin, Some(&failure.failure)) {
                                let why = failure.failure.to_string();
                                report_stopped(&own_inbox, Hook::Notify, &plugin, Some(why)).await;
                            }
                            continue;
                        }
                        Err(_) => {
                            if strike(&strikes, Hook::Notify, &plugin, None) {
                                report_stopped(&own_inbox, Hook::Notify, &plugin, None).await;
                            }
                            continue;
                        }
                    };
                    strike_cleared(&strikes, Hook::Notify, &plugin);

                    for message in reply.raised {
                        // Written before it is sent, as a note is.
                        archive
                            .raised(network.clone(), message.clone(), plugin.clone())
                            .await;
                        let first = already.insert(message.clone());
                        let event = IrcxEvent::MessageRaised {
                            network: network.clone(),
                            target: target.clone(),
                            message,
                            plugin: plugin.clone(),
                        };
                        if events.send(event).await.is_err() {
                            return;
                        }
                        // The count lives in the session, so the badge is raised by
                        // asking for it rather than by a second party keeping its
                        // own tally.
                        if first {
                            let Some(inbox) = own_inbox.upgrade() else {
                                return;
                            };
                            let raised = SessionCommand::Raised {
                                target: target.clone(),
                            };
                            if inbox.send(raised).await.is_err() {
                                return;
                            }
                        }
                    }
                }
            }
        });
    }

    /// Hands what arrived to the writer.
    pub(super) async fn persist(&self, messages: &[ChatMessage]) {
        self.archive.append(messages.to_vec()).await;
    }

    /// The words somebody was part way through, moved with the person they were
    /// for.
    pub(super) async fn move_draft(&self, from: &str, to: &str) {
        self.archive
            .move_draft(self.network.clone(), from.to_owned(), to.to_owned())
            .await;
    }

    /// Takes a mute to the nick a query was renamed to, and tells the session,
    /// which is holding the old name and would go on being quiet about a
    /// conversation nobody is in.
    pub(super) async fn move_muted(&self, from: &str, to: &str) {
        if let Err(error) = self.store.move_muted(&self.network, from, to) {
            warn!(%error, "could not take a mute to the renamed query");
            return;
        }
        let muted = match self.store.muted_targets(&self.network) {
            Ok(muted) => muted,
            Err(error) => {
                warn!(%error, "could not re-read what is muted after a rename");
                return;
            }
        };
        if let Some(inbox) = self.own_inbox.upgrade() {
            let _ = inbox.send(SessionCommand::MutedChanged { muted }).await;
        }
    }

    /// The archive is the only place a reaction outside the open window
    /// survives, so it is written whether or not the message it names is here.
    pub(super) async fn record_reaction(
        &self,
        message: &str,
        nick: &str,
        emoji: &str,
        active: bool,
    ) {
        self.archive
            .reaction(
                self.network.clone(),
                message.to_owned(),
                nick.to_owned(),
                emoji.to_owned(),
                active,
            )
            .await;
    }

    pub(super) async fn record_redaction(&self, message: &str, by: &str) {
        self.archive
            .redact(self.network.clone(), message.to_owned(), by.to_owned())
            .await;
    }

    /// The archived copy was written while the message was still in flight, so
    /// a confirmation has to reach the row it left behind.
    pub(super) async fn update(&self, message: &ChatMessage) {
        self.archive.update(message.clone()).await;
    }
}
