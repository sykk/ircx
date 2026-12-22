//! One voice room's media task: the sound devices and a link to each person
//! in the room, until the session lets go of it.

use ircx_media::devices;
use ircx_media::{Addresses, CallSetup, MediaEvent, TurnSetup};

use super::*;

pub(crate) enum RoomControl {
    /// A link to make: `None` offers, `Some` answers the other end's offer.
    Add(String, Option<String>),
    Complete(String, String),
    Remove(String),
    Muted(bool),
    Deafened(bool),
}

pub(super) async fn run_room(
    settings: ircx_ipc::CallSettings,
    room: String,
    inbox: mpsc::WeakSender<SessionCommand>,
    mut commands: mpsc::UnboundedReceiver<RoomControl>,
) {
    let (input, output) = (settings.input, settings.output);
    let opened = tokio::task::spawn_blocking(|| devices::open(input, output)).await;
    let (ports, mut sound) = match opened {
        Ok(Ok(opened)) => opened,
        Ok(Err(error)) => {
            report(&inbox, failed(Some(error.to_string()))).await;
            return;
        }
        Err(_) => {
            report(
                &inbox,
                failed(Some("the sound devices did not open".into())),
            )
            .await;
            return;
        }
    };

    let (events, mut happened) = mpsc::unbounded_channel();
    let setup = CallSetup {
        id: room.clone(),
        addresses: Addresses::Interfaces,
        stun: settings.stun,
        turn: settings.turn.map(|turn| TurnSetup {
            url: turn.url,
            username: turn.username,
            password: turn.password.unwrap_or_default(),
        }),
        relay_only: settings.relay_only,
        video: None,
    };
    let media = ircx_media::start(setup, ports, events);

    loop {
        tokio::select! {
            event = happened.recv() => {
                let command = match event {
                    Some(MediaEvent::Handshake { peer, handshake, .. }) => {
                        SessionCommand::RoomHandshake { link: peer, handshake }
                    }
                    Some(MediaEvent::Connected { peer, .. }) => SessionCommand::RoomLinkConnected { link: peer },
                    Some(MediaEvent::Closed { peer, .. }) => SessionCommand::RoomLinkClosed { link: peer },
                    Some(MediaEvent::Failed { peer: Some(peer), why, .. }) => {
                        tracing::debug!(room = %room, link = %peer, %why, "a room link failed");
                        SessionCommand::RoomLinkFailed { link: peer }
                    }
                    Some(MediaEvent::Failed { peer: None, why, problem, .. }) => {
                        warn!(room = %room, %why, "room media failed");
                        report(&inbox, failed(problem)).await;
                        return;
                    }
                    Some(MediaEvent::Speaking { peers, .. }) => SessionCommand::RoomSpeaking { links: peers },
                    Some(MediaEvent::PeerHeld { .. }) => continue,
                    None => return,
                };
                report(&inbox, command).await;
            }
            Some(text) = sound.trouble() => {
                report(&inbox, SessionCommand::RoomNote { text }).await;
            }
            control = commands.recv() => match control {
                Some(RoomControl::Add(link, remote)) => media.add_peer(link, remote),
                Some(RoomControl::Complete(link, answer)) => media.complete(link, answer),
                Some(RoomControl::Remove(link)) => media.remove_peer(link),
                Some(RoomControl::Muted(muted)) => media.set_muted(muted),
                Some(RoomControl::Deafened(deafened)) => media.set_deafened(deafened),
                None => return,
            },
        }
    }
}

fn failed(problem: Option<String>) -> SessionCommand {
    SessionCommand::RoomFailed { problem }
}

async fn report(inbox: &mpsc::WeakSender<SessionCommand>, command: SessionCommand) {
    if let Some(inbox) = inbox.upgrade() {
        let _ = inbox.send(command).await;
    }
}
