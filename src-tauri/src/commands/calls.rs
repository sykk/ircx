//! Voice and video calls and their settings.

use super::*;

/// How calls reach the other side. The TURN password is never read back.
#[tauri::command]
pub async fn call_settings(app: State<'_, App>) -> Result<CallSettings, String> {
    app.store().call_settings().map_err(describe)
}

#[tauri::command]
pub async fn set_call_settings(app: State<'_, App>, settings: CallSettings) -> Result<(), String> {
    if let Some(why) = refuse_save(&settings) {
        return Err(why);
    }
    app.store()
        .save_call_settings(&settings)
        .map_err(describe)?;
    app.sounds().settings_changed();
    Ok(())
}

/// Everybody whose call key the reader compared, with the network named.
#[tauri::command]
pub async fn verified_people(app: State<'_, App>) -> Result<Vec<VerifiedPerson>, String> {
    let rows = app.store().verified_people().map_err(describe)?;
    Ok(rows
        .into_iter()
        .map(|(network, network_name, nick)| VerifiedPerson {
            network,
            network_name,
            nick,
        })
        .collect())
}

/// Their next call shows them as not verified again.
#[tauri::command]
pub async fn forget_verified(
    app: State<'_, App>,
    network: NetworkId,
    nick: String,
) -> Result<(), String> {
    app.store()
        .forget_call_key(&network, &nick)
        .map_err(describe)?;
    let keys = app.store().call_keys(&network).map_err(describe)?;
    app.tell_if_connected(&network, SessionCommand::CallKeysChanged { keys })
        .await;
    Ok(())
}

/// The reader compared the code with `nick` and it matched.
#[tauri::command]
pub async fn verify_call_peer(
    app: State<'_, App>,
    network: NetworkId,
    nick: String,
) -> Result<(), String> {
    app.tell(&network, SessionCommand::VerifyCallPeer { nick })
        .await
}

/// When a call may not ring aloud, by the notification settings the window
/// keeps. Sent as it starts and whenever they change.
#[tauri::command]
pub async fn set_ring_rules(app: State<'_, App>, rules: RingRules) -> Result<(), String> {
    app.sounds().set_ring_rules(rules);
    Ok(())
}

#[tauri::command]
pub async fn list_audio_devices() -> Result<AudioDevices, String> {
    tauri::async_runtime::spawn_blocking(ircx_core::audio_devices)
        .await
        .map_err(|_| "The sound devices could not be listed".to_string())
}

#[tauri::command]
pub async fn list_cameras() -> Result<Vec<MediaDevice>, String> {
    tauri::async_runtime::spawn_blocking(ircx_core::cameras)
        .await
        .map_err(|_| "The cameras could not be listed".to_string())
}

#[tauri::command]
pub async fn set_call_camera(
    app: State<'_, App>,
    network: NetworkId,
    id: String,
    on: bool,
) -> Result<(), String> {
    app.tell(&network, SessionCommand::SetCallCamera { id, on })
        .await
}

/// A call's pictures, each as one message of raw bytes: a byte that is 1 for
/// this side's camera and 0 for the other side, the width and the height as
/// two bytes each, big-endian, a byte for the length of whose picture it is
/// and that many bytes of it (none outside a voice room), then the I420
/// planes. A voice room's pictures go by the network and channel. Gives back the number to
/// stop them by, so two panes on one call do not stop each other's.
#[tauri::command]
pub async fn watch_call_video(
    network: NetworkId,
    id: String,
    on_picture: tauri::ipc::Channel<tauri::ipc::InvokeResponseBody>,
) -> Result<u32, String> {
    let (watcher, mut pictures) = ircx_core::watch_call_video(&network, &id);
    tauri::async_runtime::spawn(async move {
        while let Some(picture) = pictures.recv().await {
            let frame = picture.frame;
            let from = picture.from.unwrap_or_default();
            let from = &from.as_bytes()[..from.len().min(255)];
            let mut bytes = Vec::with_capacity(6 + from.len() + frame.data.len());
            bytes.push(u8::from(picture.own));
            bytes.extend((frame.width as u16).to_be_bytes());
            bytes.extend((frame.height as u16).to_be_bytes());
            bytes.push(from.len() as u8);
            bytes.extend(from);
            bytes.extend(frame.data);
            if on_picture
                .send(tauri::ipc::InvokeResponseBody::Raw(bytes))
                .is_err()
            {
                break;
            }
        }
    });
    Ok(watcher)
}

#[tauri::command]
pub async fn unwatch_call_video(watcher: u32) -> Result<(), String> {
    ircx_core::stop_watching_call_video(watcher);
    Ok(())
}

/// The microphone test running now, if any: dropping its sender stops it.
static MICROPHONE_TEST: std::sync::Mutex<Option<tokio::sync::oneshot::Sender<()>>> =
    std::sync::Mutex::new(None);

/// How long a microphone test runs if nobody stops it.
const MICROPHONE_TEST_FOR: std::time::Duration = std::time::Duration::from_secs(15);

/// Opens the microphone alone and sends its level, 0 to 1, about 25 times a
/// second, until `stop_microphone_test`, another test, or 15 seconds. The
/// channel's last message is -1, so the page knows the test is over.
#[tauri::command]
pub async fn test_microphone(
    input: Option<String>,
    on_level: tauri::ipc::Channel<f32>,
) -> Result<(), String> {
    // Kept before the microphone opens, which can take a second: a stop in
    // the meantime has to find something to stop.
    let (stop, mut stopped) = tokio::sync::oneshot::channel();
    *MICROPHONE_TEST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(stop);
    let listening =
        tauri::async_runtime::spawn_blocking(move || ircx_core::listen_to_microphone(input))
            .await
            .map_err(|_| "The microphone could not be opened".to_string())??;
    if stopped.try_recv() != Err(tokio::sync::oneshot::error::TryRecvError::Empty) {
        drop(listening);
        let _ = on_level.send(-1.0);
        return Ok(());
    }
    tauri::async_runtime::spawn(async move {
        let until = tokio::time::Instant::now() + MICROPHONE_TEST_FOR;
        let mut every = tokio::time::interval(std::time::Duration::from_millis(40));
        loop {
            tokio::select! {
                _ = every.tick() => {}
                _ = &mut stopped => break,
                _ = tokio::time::sleep_until(until) => break,
            }
            if on_level.send(listening.level()).is_err() {
                break;
            }
        }
        drop(listening);
        let _ = on_level.send(-1.0);
    });
    Ok(())
}

#[tauri::command]
pub async fn stop_microphone_test() -> Result<(), String> {
    MICROPHONE_TEST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    Ok(())
}

/// Every network's calls, ringing, running or recently ended.
#[tauri::command]
pub async fn list_calls(app: State<'_, App>) -> Result<Vec<Call>, String> {
    Ok(app.calls().await)
}

/// Rings one person. A call already running goes on hold.
#[tauri::command]
pub async fn start_call(
    app: State<'_, App>,
    network: NetworkId,
    nick: TargetName,
    video: bool,
) -> Result<Call, String> {
    app.ask(&network, |reply| SessionCommand::StartCall {
        nick,
        video,
        reply,
    })
    .await?
}

/// Answers a call ringing here. A call already running goes on hold.
#[tauri::command]
pub async fn accept_call(
    app: State<'_, App>,
    network: NetworkId,
    id: String,
    video: bool,
) -> Result<(), String> {
    app.ask(&network, |reply| SessionCommand::AcceptCall {
        id,
        video,
        reply,
    })
    .await?
}

#[tauri::command]
pub async fn decline_call(
    app: State<'_, App>,
    network: NetworkId,
    id: String,
) -> Result<(), String> {
    app.tell(&network, SessionCommand::DeclineCall { id }).await
}

/// Ends a call from this side, whatever it got to.
#[tauri::command]
pub async fn hang_up(app: State<'_, App>, network: NetworkId, id: String) -> Result<(), String> {
    app.tell(&network, SessionCommand::HangUp { id }).await
}

#[tauri::command]
pub async fn hold_call(
    app: State<'_, App>,
    network: NetworkId,
    id: String,
    held: bool,
) -> Result<(), String> {
    app.tell(&network, SessionCommand::HoldCall { id, held })
        .await
}

#[tauri::command]
pub async fn set_call_muted(
    app: State<'_, App>,
    network: NetworkId,
    id: String,
    muted: bool,
) -> Result<(), String> {
    app.tell(&network, SessionCommand::SetCallMuted { id, muted })
        .await
}

/// Every network's voice rooms, empty ones included.
#[tauri::command]
pub async fn list_voice_rooms(app: State<'_, App>) -> Result<Vec<VoiceRoom>, String> {
    Ok(app.voice_rooms().await)
}

/// Joins a channel's voice room, leaving any other and holding any call.
#[tauri::command]
pub async fn join_voice_room(
    app: State<'_, App>,
    network: NetworkId,
    channel: TargetName,
) -> Result<(), String> {
    app.ask(&network, |reply| SessionCommand::JoinVoiceRoom {
        channel,
        reply,
    })
    .await?
}

#[tauri::command]
pub async fn leave_voice_room(app: State<'_, App>, network: NetworkId) -> Result<(), String> {
    app.tell(&network, SessionCommand::LeaveVoiceRoom).await
}

#[tauri::command]
pub async fn set_room_muted(
    app: State<'_, App>,
    network: NetworkId,
    muted: bool,
) -> Result<(), String> {
    app.tell(&network, SessionCommand::SetRoomMuted { muted })
        .await
}

#[tauri::command]
pub async fn set_room_deafened(
    app: State<'_, App>,
    network: NetworkId,
    deafened: bool,
) -> Result<(), String> {
    app.tell(&network, SessionCommand::SetRoomDeafened { deafened })
        .await
}

#[tauri::command]
pub async fn set_room_camera(
    app: State<'_, App>,
    network: NetworkId,
    on: bool,
) -> Result<(), String> {
    app.tell(&network, SessionCommand::SetRoomCamera { on })
        .await
}

/// Gives a channel a voice room or takes it away. The server lets only ops.
#[tauri::command]
pub async fn set_channel_voice(
    app: State<'_, App>,
    network: NetworkId,
    channel: TargetName,
    on: bool,
    server: Option<ircx_ipc::RoomServer>,
) -> Result<(), String> {
    app.ask(&network, |reply| SessionCommand::SetChannelVoice {
        channel,
        on,
        server,
        reply,
    })
    .await?
}

/// What is wrong with these settings, in words, or `None`.
fn refuse_save(settings: &CallSettings) -> Option<String> {
    if let Some(stun) = &settings.stun {
        // Asking is one packet over UDP; stuns: would be TLS over TCP.
        if has_scheme(stun, &["stuns:"]) {
            return Some(
                "ircx asks STUN servers over UDP, so it needs a stun: address, not stuns:".into(),
            );
        }
        if !has_scheme(stun, &["stun:"]) {
            return Some(format!(
                "\"{stun}\" is not a STUN server. It should start with stun:"
            ));
        }
    }
    match &settings.turn {
        Some(turn) => {
            // Relaying is over UDP; turns: and transport=tcp would be TLS or TCP.
            let over_tcp = turn.url.to_ascii_lowercase().contains("transport=tcp");
            if has_scheme(&turn.url, &["turns:"]) || over_tcp {
                return Some(
                    "ircx reaches TURN servers over UDP, so it needs a turn: address without transport=tcp"
                        .into(),
                );
            }
            if !has_scheme(&turn.url, &["turn:"]) {
                return Some(format!(
                    "\"{}\" is not a TURN server. It should start with turn:",
                    turn.url
                ));
            }
            if turn.username.trim().is_empty() {
                return Some("A TURN server needs a username".into());
            }
            None
        }
        None if settings.relay_only => {
            Some("Relaying every call needs a TURN server to relay through".into())
        }
        None => None,
    }
}

/// Whether `url` names one of `schemes` and something after it.
fn has_scheme(url: &str, schemes: &[&str]) -> bool {
    let url = url.trim();
    schemes.iter().any(|scheme| {
        url.get(..scheme.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
            && url.len() > scheme.len()
    })
}

#[cfg(test)]
mod tests {
    use ircx_ipc::{CallSettings, TurnServer};

    use super::refuse_save;

    fn turn(url: &str, username: &str) -> Option<TurnServer> {
        Some(TurnServer {
            url: url.into(),
            username: username.into(),
            password: None,
        })
    }

    #[test]
    fn nothing_set_is_fine() {
        assert_eq!(refuse_save(&CallSettings::default()), None);
    }

    #[test]
    fn servers_must_say_what_they_are() {
        let stun = |url: &str| CallSettings {
            stun: Some(url.into()),
            ..CallSettings::default()
        };
        assert_eq!(refuse_save(&stun("stun:stun.example.org:3478")), None);
        assert_eq!(refuse_save(&stun("STUN:stun.example.org")), None);
        assert!(refuse_save(&stun("stuns:stun.example.org")).is_some());
        assert!(refuse_save(&stun("stun.example.org")).is_some());
        assert!(refuse_save(&stun("stun:")).is_some());

        let relay = |url: &str, username: &str| CallSettings {
            turn: turn(url, username),
            ..CallSettings::default()
        };
        assert_eq!(refuse_save(&relay("turn:turn.example.org", "sykk")), None);
        assert!(refuse_save(&relay("turns:turn.example.org", "sykk")).is_some());
        assert!(refuse_save(&relay("turn:turn.example.org?transport=tcp", "sykk")).is_some());
        assert!(refuse_save(&relay("stun:turn.example.org", "sykk")).is_some());
        assert!(refuse_save(&relay("turn:turn.example.org", " ")).is_some());
    }

    #[test]
    fn relaying_everything_needs_a_relay() {
        let settings = CallSettings {
            relay_only: true,
            ..CallSettings::default()
        };
        assert!(refuse_save(&settings).is_some());

        let settings = CallSettings {
            relay_only: true,
            turn: turn("turn:turn.example.org", "sykk"),
            ..CallSettings::default()
        };
        assert_eq!(refuse_save(&settings), None);
    }
}
