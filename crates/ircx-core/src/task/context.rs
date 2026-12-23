//! What a connection's task does with what the session asks of it: archive writes and transfers.

use super::*;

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

    /// The call settings as they are now, with the TURN password.
    #[cfg(feature = "calls")]
    fn call_settings(&self) -> ircx_ipc::CallSettings {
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
        settings
    }

    /// Puts a call's media on its own task.
    #[cfg(feature = "calls")]
    pub(super) fn start_call(&self, id: String, video: bool, camera: bool, remote: Option<String>) {
        let (control, commands) = mpsc::unbounded_channel();
        let inbox = self.own_inbox.clone();
        // Read when the call starts, so a change made during one waits for
        // the next.
        let settings = self.call_settings();
        tokio::spawn(call::run_call(
            self.network.clone(),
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
    fn running_rooms(
        &self,
    ) -> std::sync::MutexGuard<'_, HashMap<String, mpsc::UnboundedSender<room::RoomControl>>> {
        self.rooms.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[cfg(feature = "calls")]
    fn start_room(&self, id: String, channel: String) {
        let (control, commands) = mpsc::unbounded_channel();
        let settings = self.call_settings();
        tokio::spawn(room::run_room(
            settings,
            (self.network.clone(), channel),
            id.clone(),
            self.own_inbox.clone(),
            commands,
        ));
        self.running_rooms().insert(id, control);
    }

    #[cfg(feature = "calls")]
    fn start_server_room(&self, id: String, channel: String, url: String, token: String, placeholder: Vec<u8>) {
        let (control, commands) = mpsc::unbounded_channel();
        let join = room::ServerJoin {
            url,
            token,
            placeholder,
        };
        tokio::spawn(room::run_server_room(
            self.call_settings(),
            (self.network.clone(), channel),
            join,
            self.own_inbox.clone(),
            commands,
        ));
        self.running_rooms().insert(id, control);
    }

    #[cfg(feature = "calls")]
    fn tell_room(&self, id: &str, control: room::RoomControl) {
        if let Some(room) = self.running_rooms().get(id) {
            let _ = room.send(control);
        }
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
                }
                Action::Remember(target) => {
                    self.archive.remember(self.network.clone(), target).await;
                }
                Action::Forget(target) => {
                    self.archive.forget(self.network.clone(), target).await;
                }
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
                Action::RememberCallKey { nick, key } => {
                    if let Err(error) = self.store.remember_call_key(&self.network, &nick, &key) {
                        warn!(%error, %nick, "could not write a call key down");
                    }
                }
                #[cfg(feature = "calls")]
                Action::VerifyCallKey { nick, key } => {
                    if let Err(error) = self.store.verify_call_key(&self.network, &nick, &key) {
                        warn!(%error, %nick, "could not write a verified call key down");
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
                #[cfg(feature = "calls")]
                Action::OpenRoom { room, channel } => self.start_room(room, channel),
                #[cfg(feature = "calls")]
                Action::RoomCamera { room, on } => {
                    self.tell_room(&room, room::RoomControl::Camera(on));
                }
                #[cfg(feature = "calls")]
                Action::RoomPeer { room, link, remote } => {
                    self.tell_room(&room, room::RoomControl::Add(link, remote));
                }
                #[cfg(feature = "calls")]
                Action::RoomPeerAnswer { room, link, remote } => {
                    self.tell_room(&room, room::RoomControl::Complete(link, remote));
                }
                #[cfg(feature = "calls")]
                Action::RoomPeerGone { room, link } => {
                    self.tell_room(&room, room::RoomControl::Remove(link));
                }
                #[cfg(feature = "calls")]
                Action::MuteRoom { room, muted } => {
                    self.tell_room(&room, room::RoomControl::Muted(muted));
                }
                #[cfg(feature = "calls")]
                Action::DeafenRoom { room, deafened } => {
                    self.tell_room(&room, room::RoomControl::Deafened(deafened));
                }
                #[cfg(feature = "calls")]
                Action::CloseRoom { room } => {
                    self.running_rooms().remove(&room);
                }
                #[cfg(feature = "calls")]
                Action::OpenServerRoom {
                    room,
                    channel,
                    url,
                    token,
                    placeholder,
                } => self.start_server_room(room, channel, url, token, placeholder),
                #[cfg(feature = "calls")]
                Action::RoomKey { room, key } => self.tell_room(&room, room::RoomControl::Key(key)),
                Action::Close => control = Control::Stop,
            }
        }
        control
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
