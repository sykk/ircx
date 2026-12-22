//! One call's media task: the sound devices, the camera and the connection,
//! from the handshake until the session lets go of it.

use std::sync::mpsc as sync;
use std::thread;

use ircx_media::video::{Frame, Shown};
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
    network: NetworkId,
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
    // What the window's pictures of this call go by.
    let shown_as = (network, id.clone());
    let (ports, mut sound) = match opened {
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
    let mut camera: Option<OpenCamera> = None;
    let (camera_gone, mut gone) = mpsc::unbounded_channel::<Arc<()>>();
    let video = if wanted.video {
        if wanted.camera {
            camera = open_camera(
                &shown_as,
                chosen_camera.clone(),
                &inbox,
                &camera_gone,
                |problem| camera_failed(&id, problem),
            )
            .await;
        }
        let (screen, mut shown) = mpsc::channel::<Shown>(2);
        let picture_of = shown_as.clone();
        tokio::spawn(async move {
            while let Some(Shown { frame, .. }) = shown.recv().await {
                call_video::show(&picture_of, false, None, frame);
            }
        });
        Some(VideoLink {
            camera: camera.as_mut().and_then(|camera| camera.frames.take()),
            screen,
        })
    } else {
        None
    };

    let (events, mut happened) = mpsc::unbounded_channel();
    let setup = CallSetup {
        id: id.clone(),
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
    media.add_peer(id.clone(), offer);

    loop {
        tokio::select! {
            event = happened.recv() => {
                let command = match event {
                    Some(MediaEvent::Handshake { handshake, .. }) => SessionCommand::CallHandshake {
                        id: id.clone(),
                        handshake,
                    },
                    Some(MediaEvent::Connected { .. }) => SessionCommand::CallConnected { id: id.clone() },
                    Some(MediaEvent::PeerHeld { held, .. }) => {
                        SessionCommand::CallPeerHeld { id: id.clone(), held }
                    }
                    Some(MediaEvent::Speaking { own, peers, .. }) => {
                        let peer = !peers.is_empty();
                        SessionCommand::CallSpeaking { id: id.clone(), own, peer }
                    }
                    Some(MediaEvent::Closed { .. }) => {
                        report(&inbox, SessionCommand::CallClosed { id: id.clone() }).await;
                        return;
                    }
                    Some(MediaEvent::Failed { why, problem, .. }) => {
                        warn!(call = %id, %why, "call media failed");
                        report(&inbox, failed(&id, problem)).await;
                        return;
                    }
                    None => return,
                };
                report(&inbox, command).await;
            }
            // The devices look after themselves; the person hears about it.
            Some(text) = sound.trouble() => {
                report(&inbox, SessionCommand::CallNote { id: id.clone(), text }).await;
            }
            // Only for the camera open now: one turned off ends as well.
            Some(which) = gone.recv() => {
                if camera.as_ref().is_some_and(|camera| Arc::ptr_eq(&camera.which, &which)) {
                    camera = None;
                    media.set_camera(None);
                    let problem = "Your camera stopped, so the call goes on without your picture";
                    report(&inbox, camera_failed(&id, problem.into())).await;
                }
            }
            control = commands.recv() => match control {
                Some(CallControl::Complete(answer)) => media.complete(id.clone(), answer),
                Some(CallControl::Held(held)) => media.set_held(held),
                Some(CallControl::Muted(muted)) => media.set_muted(muted),
                Some(CallControl::Camera(true)) if wanted.video && camera.is_none() => {
                    camera = open_camera(&shown_as, chosen_camera.clone(), &inbox, &camera_gone, |problem| {
                camera_failed(&id, problem)
            })
            .await;
                    media.set_camera(camera.as_mut().and_then(|camera| camera.frames.take()));
                }
                Some(CallControl::Camera(true)) => {}
                Some(CallControl::Camera(false)) => {
                    // Dropping the camera closes it; the call sends no pictures.
                    camera = None;
                    media.set_camera(None);
                }
                // The session let go: dropping `media`, `sound` and the
                // camera ends them all.
                None => return,
            },
        }
    }
}

pub(super) struct OpenCamera {
    /// Its frames for the call, taken once.
    pub(super) frames: Option<sync::Receiver<Frame>>,
    /// Tells this opening of the camera from an earlier one.
    pub(super) which: Arc<()>,
    /// Dropping it closes the camera.
    _camera: camera::Camera,
}

/// Opens the camera, and splits its frames between the call and the
/// self-view. A camera that will not open is reported, and the call goes on.
/// One whose frames end says so on `gone`.
pub(super) async fn open_camera(
    call: &(NetworkId, String),
    chosen: Option<String>,
    inbox: &mpsc::WeakSender<SessionCommand>,
    gone: &mpsc::UnboundedSender<Arc<()>>,
    failed: impl FnOnce(String) -> SessionCommand,
) -> Option<OpenCamera> {
    let opened = tokio::task::spawn_blocking(move || camera::open(chosen)).await;
    let (frames, opened) = match opened {
        Ok(Ok(opened)) => opened,
        Ok(Err(error)) => {
            report(inbox, failed(error.to_string())).await;
            return None;
        }
        Err(_) => {
            report(inbox, failed("The camera could not be opened".into())).await;
            return None;
        }
    };
    let (to_call, for_call) = sync::sync_channel(2);
    let own = call.clone();
    let which = Arc::new(());
    let (ended, gone) = (which.clone(), gone.clone());
    // A thread, since the camera's channel blocks; it ends with the camera.
    let _ = thread::Builder::new()
        .name("ircx-camera-split".into())
        .spawn(move || {
            let mut count = 0u32;
            while let Ok(frame) = frames.recv() {
                if count.is_multiple_of(SELF_VIEW_EVERY) {
                    call_video::show(&own, true, None, frame.clone());
                }
                count = count.wrapping_add(1);
                if let Err(sync::TrySendError::Disconnected(_)) = to_call.try_send(frame) {
                    return;
                }
            }
            let _ = gone.send(ended);
        });
    Some(OpenCamera {
        frames: Some(for_call),
        which,
        _camera: opened,
    })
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
