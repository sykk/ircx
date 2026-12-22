//! Networks and their tasks: connecting, saving and removing, and asking or telling a network's task something.

use super::*;

impl App {
    pub async fn connect(&self, network: &NetworkId) -> Result<(), String> {
        let config = self.config(network)?;
        let password = match config.sasl {
            Some(_) => self.store.sasl_password(network).map_err(describe)?,
            None => None,
        };
        let session = SessionConfig::from_network(network.clone(), &config, password);

        // Spawning under the guard keeps two concurrent connects from leaving
        // an orphaned connection task behind.
        let mut networks = self.guard();
        if networks
            .get(network)
            .is_some_and(|handle| !handle.commands().is_closed())
        {
            return Err(format!(
                "Already connected to {} — disconnect it before connecting again",
                config.name
            ));
        }
        networks.insert(
            network.clone(),
            spawn_network(session, self.store.clone(), self.events.clone()),
        );
        Ok(())
    }

    /// Stopping something already stopped is not an error.
    pub async fn disconnect(
        &self,
        network: &NetworkId,
        quit_message: Option<String>,
    ) -> Result<(), String> {
        // Bound first: an `if let` would hold the guard across the shutdown.
        let handle = self.guard().remove(network);
        if let Some(handle) = handle {
            handle
                .shutdown(Some(quit_message.unwrap_or_else(|| DEFAULT_QUIT.into())))
                .await;
        }
        self.publish(IrcxEvent::ConnectionChanged {
            network: network.clone(),
            status: ConnectionStatus::Disconnected,
        })
        .await;
        Ok(())
    }

    pub async fn save_network(&self, config: NetworkConfig) -> Result<NetworkId, String> {
        let id = self.store.save_network(&config).map_err(describe)?;
        // A running session keeps the settings it connected with, so its own
        // events stay authoritative until the user reconnects it.
        if self.sender(&id).is_none() {
            self.publish(IrcxEvent::NetworkUpdated {
                network: offline(&id, &config),
            })
            .await;
        }
        Ok(id)
    }

    pub async fn remove_network(&self, network: &NetworkId) -> Result<(), String> {
        // Bound first: an `if let` would hold the guard across the shutdown.
        let handle = self.guard().remove(network);
        if let Some(handle) = handle {
            handle.shutdown(Some(DEFAULT_QUIT.into())).await;
        }
        self.store.remove_network(network).map_err(describe)?;
        self.publish(IrcxEvent::NetworkRemoved {
            network: network.clone(),
        })
        .await;
        Ok(())
    }

    /// A call on `network` is running, so any on another goes on hold: a
    /// session holds its own, and knows nothing of the others. Never waits,
    /// since the caller is what empties the queue a session may be stuck on.
    #[cfg(feature = "calls")]
    pub fn hold_calls_elsewhere(&self, network: &NetworkId) {
        let others: Vec<_> = self
            .guard()
            .iter()
            .filter(|(id, _)| *id != network)
            .map(|(_, handle)| handle.commands())
            .collect();
        for other in others {
            tokio::spawn(async move {
                let _ = other.send(SessionCommand::HoldCalls).await;
            });
        }
    }

    pub async fn ask<T, F>(&self, network: &NetworkId, command: F) -> Result<T, String>
    where
        F: FnOnce(oneshot::Sender<T>) -> SessionCommand,
    {
        let sender = self.require(network)?;
        let (reply, answer) = oneshot::channel();
        // One deadline over the enqueue and the answer together.
        let asked = async {
            sender
                .send(command(reply))
                .await
                .map_err(|_| self.not_connected(network))?;
            answer.await.map_err(|_| self.stopped_responding(network))
        };
        match timeout(REPLY_TIMEOUT, asked).await {
            Ok(outcome) => outcome,
            Err(_) => Err(self.stopped_responding(network)),
        }
    }

    /// The same, for a command the session cannot answer on its own: it puts
    /// the request on the wire and parks the reply until the server's own
    /// answer comes back.
    pub async fn ask_server<T, F>(
        &self,
        network: &NetworkId,
        command: F,
    ) -> Result<Option<T>, String>
    where
        F: FnOnce(oneshot::Sender<T>) -> SessionCommand,
    {
        let sender = self.require(network)?;
        let (reply, answer) = oneshot::channel();
        match timeout(REPLY_TIMEOUT, sender.send(command(reply))).await {
            Ok(Ok(())) => {}
            Ok(Err(_)) => return Err(self.not_connected(network)),
            Err(_) => return Err(self.stopped_responding(network)),
        }
        self.answered_in_time(network, answer).await
    }

    /// The waiting half of `ask_server`, apart from the asking half so that a
    /// test can hold the other end.
    pub(super) async fn answered_in_time<T>(
        &self,
        network: &NetworkId,
        answer: oneshot::Receiver<T>,
    ) -> Result<Option<T>, String> {
        match timeout(ROUND_TRIP_TIMEOUT, answer).await {
            Ok(Ok(value)) => Ok(Some(value)),
            // The session dropped the reply rather than answering it, which is
            // the session gone and not the server being slow.
            Ok(Err(_)) => Err(self.stopped_responding(network)),
            Err(_) => Ok(None),
        }
    }

    pub async fn tell(&self, network: &NetworkId, command: SessionCommand) -> Result<(), String> {
        let sender = self.require(network)?;
        // Bounded for the reason `ask` is: the enqueue is the part that hangs.
        match timeout(REPLY_TIMEOUT, sender.send(command)).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(_)) => Err(self.not_connected(network)),
            Err(_) => Err(self.stopped_responding(network)),
        }
    }

    /// Parts a channel or closes a query on the server when connected; when
    /// disconnected, drops it from persistence and tells the UI anyway.
    pub async fn close_target(
        &self,
        network: &NetworkId,
        target: &TargetName,
    ) -> Result<(), String> {
        if self.sender(network).is_some() {
            self.tell_if_connected(
                network,
                SessionCommand::CloseTarget {
                    target: target.clone(),
                },
            )
            .await;
            return Ok(());
        }

        let is_channel = self
            .store
            .open_targets(network)
            .map_err(describe)?
            .into_iter()
            .find(|open| open.name() == target)
            .is_some_and(|open| matches!(open, OpenTarget::Channel(_)))
            || looks_like_channel(target);

        self.store
            .forget_target(network, target)
            .map_err(describe)?;

        if is_channel {
            self.publish(IrcxEvent::ChannelRemoved {
                network: network.clone(),
                name: target.clone(),
            })
            .await;
        } else {
            self.publish(IrcxEvent::QueryRemoved {
                network: network.clone(),
                nick: target.clone(),
            })
            .await;
        }
        Ok(())
    }

    /// For commands whose whole effect is on the server: with no session there
    /// is nobody to tell, and nothing the user could do about it.
    pub async fn tell_if_connected(&self, network: &NetworkId, command: SessionCommand) {
        let Some(sender) = self.sender(network) else {
            return;
        };
        match timeout(REPLY_TIMEOUT, sender.send(command)).await {
            Ok(Ok(())) => {}
            Ok(Err(_)) => warn!(network, "a session ended before it could be told"),
            Err(_) => warn!(
                network,
                "a session stopped taking commands before it could be told"
            ),
        }
    }

    pub(super) fn stopped_responding(&self, network: &NetworkId) -> String {
        format!(
            "{} stopped responding — reconnect it and try again",
            self.network_name(network)
        )
    }

    pub(super) fn sender(&self, network: &NetworkId) -> Option<mpsc::Sender<SessionCommand>> {
        self.guard().get(network).map(NetworkHandle::commands)
    }

    /// Every running network's transfers.
    #[cfg(feature = "dcc")]
    pub async fn transfers(&self) -> Vec<Transfer> {
        let senders: Vec<mpsc::Sender<SessionCommand>> =
            self.guard().values().map(NetworkHandle::commands).collect();
        let mut moving = Vec::new();
        for sender in senders {
            let (reply, answer) = oneshot::channel();
            if sender
                .send(SessionCommand::Transfers { reply })
                .await
                .is_err()
            {
                continue;
            }
            if let Ok(Ok(held)) = timeout(REPLY_TIMEOUT, answer).await {
                moving.extend(held);
            }
        }
        moving
    }

    /// Every running network's calls.
    #[cfg(feature = "calls")]
    pub async fn calls(&self) -> Vec<Call> {
        let senders: Vec<mpsc::Sender<SessionCommand>> =
            self.guard().values().map(NetworkHandle::commands).collect();
        let mut calls = Vec::new();
        for sender in senders {
            let (reply, answer) = oneshot::channel();
            if sender.send(SessionCommand::Calls { reply }).await.is_err() {
                continue;
            }
            if let Ok(Ok(held)) = timeout(REPLY_TIMEOUT, answer).await {
                calls.extend(held);
            }
        }
        calls
    }

    /// Every running network's voice rooms.
    #[cfg(feature = "calls")]
    pub async fn voice_rooms(&self) -> Vec<ircx_ipc::VoiceRoom> {
        let senders: Vec<mpsc::Sender<SessionCommand>> =
            self.guard().values().map(NetworkHandle::commands).collect();
        let mut rooms = Vec::new();
        for sender in senders {
            let (reply, answer) = oneshot::channel();
            if sender
                .send(SessionCommand::VoiceRooms { reply })
                .await
                .is_err()
            {
                continue;
            }
            if let Ok(Ok(held)) = timeout(REPLY_TIMEOUT, answer).await {
                rooms.extend(held);
            }
        }
        rooms
    }

    /// The host and port a network's connection goes to, which is what the
    /// address in an offer is worked out against.
    #[cfg(feature = "dcc")]
    pub fn endpoint(&self, network: &NetworkId) -> Result<(String, u16), String> {
        let config = self.config(network)?;
        Ok((config.host, config.port))
    }

    pub(super) fn require(
        &self,
        network: &NetworkId,
    ) -> Result<mpsc::Sender<SessionCommand>, String> {
        self.sender(network)
            .ok_or_else(|| self.not_connected(network))
    }

    pub(super) fn config(&self, network: &NetworkId) -> Result<NetworkConfig, String> {
        self.store
            .list_networks()
            .map_err(describe)?
            .into_iter()
            .find(|config| config.id.as_ref() == Some(network))
            .ok_or_else(|| "That network is no longer configured — add it again".to_string())
    }

    /// The name the user gave the network, falling back to its id if the
    /// config has since been deleted.
    pub(super) fn network_name(&self, network: &NetworkId) -> String {
        self.config(network)
            .map(|config| config.name)
            .unwrap_or_else(|_| network.clone())
    }

    pub(super) fn not_connected(&self, network: &NetworkId) -> String {
        format!(
            "Not connected to {} — connect first",
            self.network_name(network)
        )
    }
}
