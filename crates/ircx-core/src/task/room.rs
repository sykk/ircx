//! One voice room's media task: the sound devices, the camera and a link to
//! each person in the room, until the session lets go of it.

use std::sync::Arc;

use ircx_media::devices;
use ircx_media::video::Shown;
use ircx_media::{Addresses, CallSetup, MediaEvent, TurnSetup, VideoLink};

use super::call::{open_camera, OpenCamera};
use super::*;
use crate::call_video;

pub(crate) enum RoomControl {
    /// A link to make: `None` offers, `Some` answers the other end's offer.
    Add(String, Option<String>),
    Complete(String, String),
    Remove(String),
    Muted(bool),
    Deafened(bool),
    Camera(bool),
    /// A LiveKit room's key.
    #[cfg_attr(not(feature = "livekit"), allow(dead_code))]
    Key(Vec<u8>),
}

#[cfg_attr(not(feature = "livekit"), allow(dead_code))]
pub(crate) struct ServerJoin {
    pub(crate) url: String,
    pub(crate) token: String,
    pub(crate) placeholder: Vec<u8>,
}

pub(super) async fn run_room(
    settings: ircx_ipc::CallSettings,
    shown_as: (NetworkId, String),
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

    // Every room offers pictures, so a camera can come on later without
    // asking anyone again; each picture says whose link it came over.
    let chosen_camera = settings.camera.clone();
    let mut camera: Option<OpenCamera> = None;
    let (camera_gone, mut gone) = mpsc::unbounded_channel::<Arc<()>>();
    let (screen, mut shown) = mpsc::channel::<Shown>(8);
    let picture_of = shown_as.clone();
    tokio::spawn(async move {
        while let Some(Shown { peer, frame }) = shown.recv().await {
            call_video::show(&picture_of, false, Some(peer), frame);
        }
    });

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
        video: Some(VideoLink {
            camera: None,
            screen,
        }),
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
            Some(which) = gone.recv() => {
                if camera.as_ref().is_some_and(|camera| Arc::ptr_eq(&camera.which, &which)) {
                    camera = None;
                    media.set_camera(None);
                    let problem = "Your camera stopped, so the room goes on without your picture";
                    report(&inbox, camera_failed(problem.into())).await;
                }
            }
            control = commands.recv() => match control {
                Some(RoomControl::Add(link, remote)) => media.add_peer(link, remote),
                Some(RoomControl::Complete(link, answer)) => media.complete(link, answer),
                Some(RoomControl::Remove(link)) => media.remove_peer(link),
                Some(RoomControl::Muted(muted)) => media.set_muted(muted),
                Some(RoomControl::Deafened(deafened)) => media.set_deafened(deafened),
                Some(RoomControl::Camera(true)) if camera.is_none() => {
                    camera = open_camera(&shown_as, chosen_camera.clone(), &inbox, &camera_gone, camera_failed).await;
                    media.set_camera(camera.as_mut().and_then(|camera| camera.frames.take()));
                }
                Some(RoomControl::Camera(true)) => {}
                Some(RoomControl::Camera(false)) => {
                    camera = None;
                    media.set_camera(None);
                }
                Some(RoomControl::Key(_)) => {}
                None => return,
            },
        }
    }
}

/// A room a LiveKit server carries: the same devices and camera, and the
/// server in place of the links.
#[cfg(feature = "livekit")]
pub(super) async fn run_server_room(
    settings: ircx_ipc::CallSettings,
    shown_as: (NetworkId, String),
    join: ServerJoin,
    inbox: mpsc::WeakSender<SessionCommand>,
    mut commands: mpsc::UnboundedReceiver<RoomControl>,
) {
    use ircx_media::server::{start_server, ServerEvent, ServerSetup};

    let (input, output) = (settings.input, settings.output);
    let opened = tokio::task::spawn_blocking(|| devices::open(input, output)).await;
    let (ports, mut sound) = match opened {
        Ok(Ok(opened)) => opened,
        Ok(Err(error)) => {
            report(&inbox, failed(Some(error.to_string()))).await;
            return;
        }
        Err(_) => {
            report(&inbox, failed(Some("the sound devices did not open".into()))).await;
            return;
        }
    };
    let chosen_camera = settings.camera.clone();
    let mut camera: Option<OpenCamera> = None;
    let (camera_gone, mut gone) = mpsc::unbounded_channel::<Arc<()>>();
    let (screen, mut shown) = mpsc::channel::<Shown>(8);
    let picture_of = shown_as.clone();
    tokio::spawn(async move {
        while let Some(Shown { peer, frame }) = shown.recv().await {
            call_video::show(&picture_of, false, Some(peer), frame);
        }
    });

    let (events, mut happened) = mpsc::unbounded_channel();
    let setup = ServerSetup {
        url: join.url,
        token: join.token,
        placeholder_key: join.placeholder,
        screen,
    };
    let media = start_server(setup, ports, events);

    loop {
        tokio::select! {
            event = happened.recv() => {
                let command = match event {
                    Some(ServerEvent::Connected { identity, joined_at }) => {
                        SessionCommand::RoomServerJoined { identity, joined_at }
                    }
                    Some(ServerEvent::People(people)) => SessionCommand::RoomPeople {
                        people: people
                            .into_iter()
                            .map(|p| crate::ServerPerson {
                                identity: p.identity,
                                name: p.name,
                                joined_at: p.joined_at,
                            })
                            .collect(),
                    },
                    Some(ServerEvent::Speaking { peers, .. }) => SessionCommand::RoomSpeaking { links: peers },
                    Some(ServerEvent::MayTalk(may)) => SessionCommand::RoomMayTalk { may },
                    Some(ServerEvent::Ended { problem }) => {
                        report(&inbox, failed(problem)).await;
                        return;
                    }
                    None => return,
                };
                report(&inbox, command).await;
            }
            Some(text) = sound.trouble() => {
                report(&inbox, SessionCommand::RoomNote { text }).await;
            }
            Some(which) = gone.recv() => {
                if camera.as_ref().is_some_and(|camera| Arc::ptr_eq(&camera.which, &which)) {
                    camera = None;
                    media.set_camera(None);
                    let problem = "Your camera stopped, so the room goes on without your picture";
                    report(&inbox, camera_failed(problem.into())).await;
                }
            }
            control = commands.recv() => match control {
                Some(RoomControl::Muted(muted)) => media.set_muted(muted),
                Some(RoomControl::Deafened(deafened)) => media.set_deafened(deafened),
                Some(RoomControl::Key(key)) => media.set_key(key),
                Some(RoomControl::Camera(true)) if camera.is_none() => {
                    camera = open_camera(&shown_as, chosen_camera.clone(), &inbox, &camera_gone, camera_failed).await;
                    media.set_camera(camera.as_mut().and_then(|camera| camera.frames.take()));
                }
                Some(RoomControl::Camera(false)) => {
                    camera = None;
                    media.set_camera(None);
                }
                Some(_) => {}
                None => return,
            },
        }
    }
}

/// This build cannot join a LiveKit room.
#[cfg(not(feature = "livekit"))]
pub(super) async fn run_server_room(
    _settings: ircx_ipc::CallSettings,
    _shown_as: (NetworkId, String),
    _join: ServerJoin,
    inbox: mpsc::WeakSender<SessionCommand>,
    _commands: mpsc::UnboundedReceiver<RoomControl>,
) {
    let problem = "this build of ircx cannot join rooms a LiveKit server carries".to_string();
    report(&inbox, failed(Some(problem))).await;
}

fn camera_failed(problem: String) -> SessionCommand {
    SessionCommand::RoomCameraFailed { problem }
}

fn failed(problem: Option<String>) -> SessionCommand {
    SessionCommand::RoomFailed { problem }
}

async fn report(inbox: &mpsc::WeakSender<SessionCommand>, command: SessionCommand) {
    if let Some(inbox) = inbox.upgrade() {
        let _ = inbox.send(command).await;
    }
}
