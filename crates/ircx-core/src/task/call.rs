//! One call's media task: the sound devices, the camera and the connection,
//! from the handshake until the session lets go of it.

use std::sync::mpsc as sync;
use std::thread;

use ircx_media::video::Frame;
use ircx_media::{camera, devices};
use ircx_media::{Addresses, CallSetup, MediaEvent, TurnSetup, VideoLink};

use super::*;
use crate::call_video;

pub(crate) enum CallControl {
    /// The other side's answer to this side's offer.
    Complete(String),
    Held(bool),
    Muted(bool),
    Camera(bool),
}

/// What a call carries, as the session settled it.
pub(crate) struct Media {
    /// Whether there are pictures at all.
    pub(crate) video: bool,
    /// Whether this side's camera starts on.
    pub(crate) camera: bool,
}

/// How often the self-view gets a frame: every third, eight a second, which
/// is plenty for a picture of oneself the size of a stamp.
const SELF_VIEW_EVERY: u32 = 3;

pub(super) async fn run_call(
    id: String,
    wanted: Media,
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

    let chosen_camera = settings.camera.clone();
    let mut camera = None;
    let video = if wanted.video {
        if wanted.camera {
            camera = open_camera(&id, chosen_camera.clone(), &inbox).await;
        }
        let (screen, mut shown) = mpsc::channel::<Frame>(2);
        let picture_of = id.clone();
        tokio::spawn(async move {
            while let Some(frame) = shown.recv().await {
                call_video::show(&picture_of, false, frame);
            }
        });
        Some(VideoLink {
            camera: camera.as_mut().and_then(|(frames, _)| frames.take()),
            screen,
        })
    } else {
        None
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
        video,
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
                Some(CallControl::Camera(true)) if wanted.video && camera.is_none() => {
                    camera = open_camera(&id, chosen_camera.clone(), &inbox).await;
                    media.set_camera(camera.as_mut().and_then(|(frames, _)| frames.take()));
                }
                Some(CallControl::Camera(true)) => {}
                Some(CallControl::Camera(false)) => {
                    // Dropping the camera closes it; the call sends no pictures.
                    camera = None;
                    media.set_camera(None);
                }
                // The session let go: dropping `media`, `_sound` and the
                // camera ends them all.
                None => return,
            },
        }
    }
}

/// An open camera: its frames for the call, taken once, and the camera itself.
type OpenCamera = (Option<sync::Receiver<Frame>>, camera::Camera);

/// Opens the camera, and splits its frames between the call and the
/// self-view. A camera that will not open is reported, and the call goes on.
async fn open_camera(
    id: &str,
    chosen: Option<String>,
    inbox: &mpsc::WeakSender<SessionCommand>,
) -> Option<OpenCamera> {
    let opened = tokio::task::spawn_blocking(move || camera::open(chosen)).await;
    let (frames, opened) = match opened {
        Ok(Ok(opened)) => opened,
        Ok(Err(error)) => {
            let problem = error.to_string();
            report(inbox, camera_failed(id, problem)).await;
            return None;
        }
        Err(_) => {
            let problem = "The camera could not be opened".to_string();
            report(inbox, camera_failed(id, problem)).await;
            return None;
        }
    };
    let (to_call, for_call) = sync::sync_channel(2);
    let own = id.to_string();
    // A thread, since the camera's channel blocks; it ends with the camera.
    let _ = thread::Builder::new()
        .name("ircx-camera-split".into())
        .spawn(move || {
            let mut count = 0u32;
            while let Ok(frame) = frames.recv() {
                if count.is_multiple_of(SELF_VIEW_EVERY) {
                    call_video::show(&own, true, frame.clone());
                }
                count = count.wrapping_add(1);
                if let Err(sync::TrySendError::Disconnected(_)) = to_call.try_send(frame) {
                    return;
                }
            }
        });
    Some((Some(for_call), opened))
}

fn camera_failed(id: &str, problem: String) -> SessionCommand {
    SessionCommand::CallCameraFailed {
        id: id.to_string(),
        problem,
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
