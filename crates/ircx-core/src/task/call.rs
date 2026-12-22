//! One call's media task: the sound devices and the connection, from the
//! handshake until the session lets go of it.

use ircx_media::devices;
use ircx_media::{Addresses, CallSetup, MediaEvent, TurnSetup};

use super::*;

pub(crate) enum CallControl {
    /// The other side's answer to this side's offer.
    Complete(String),
    Held(bool),
    Muted(bool),
}

pub(super) async fn run_call(
    id: String,
    // Video is a later step; the camera is not opened yet.
    _video: bool,
    offer: Option<String>,
    settings: ircx_ipc::CallSettings,
    inbox: mpsc::WeakSender<SessionCommand>,
    mut commands: mpsc::UnboundedReceiver<CallControl>,
) {
    // Opening a device can block for a moment, so not on a runtime thread.
    let (input, output) = (settings.input, settings.output);
    let opened = tokio::task::spawn_blocking(|| devices::open(input, output)).await;
    let (ports, _sound) = match opened {
        Ok(Ok(opened)) => opened,
        Ok(Err(error)) => {
            report(&inbox, failed(&id, Some(error.to_string()))).await;
            return;
        }
        Err(_) => {
            report(
                &inbox,
                failed(&id, Some("the sound devices did not open".into())),
            )
            .await;
            return;
        }
    };

    let (events, mut happened) = mpsc::unbounded_channel();
    let setup = CallSetup {
        id: id.clone(),
        offer,
        addresses: Addresses::Interfaces,
        stun: settings.stun,
        turn: settings.turn.map(|turn| TurnSetup {
            url: turn.url,
            username: turn.username,
            password: turn.password.unwrap_or_default(),
        }),
        relay_only: settings.relay_only,
        // Pictures reach the window in a later step; until then a video call
        // carries its sound.
        video: None,
    };
    let media = ircx_media::start(setup, ports, events);

    loop {
        tokio::select! {
            event = happened.recv() => {
                let command = match event {
                    Some(MediaEvent::Handshake { handshake, .. }) => SessionCommand::CallHandshake {
                        id: id.clone(),
                        handshake,
                    },
                    Some(MediaEvent::Connected { .. }) => SessionCommand::CallConnected { id: id.clone() },
                    Some(MediaEvent::Failed { why, problem, .. }) => {
                        warn!(call = %id, %why, "call media failed");
                        report(&inbox, failed(&id, problem)).await;
                        return;
                    }
                    None => return,
                };
                report(&inbox, command).await;
            }
            control = commands.recv() => match control {
                Some(CallControl::Complete(answer)) => media.complete(answer),
                Some(CallControl::Held(held)) => media.set_held(held),
                Some(CallControl::Muted(muted)) => media.set_muted(muted),
                // The session let go: dropping `media` and `_sound` ends both.
                None => return,
            },
        }
    }
}

fn failed(id: &str, problem: Option<String>) -> SessionCommand {
    SessionCommand::CallFailed {
        id: id.to_string(),
        problem,
    }
}

async fn report(inbox: &mpsc::WeakSender<SessionCommand>, command: SessionCommand) {
    if let Some(inbox) = inbox.upgrade() {
        let _ = inbox.send(command).await;
    }
}
