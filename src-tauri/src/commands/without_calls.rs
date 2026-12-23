//! The call commands in a build without calls.

use super::*;

const NO_CALLS: &str = "This build of ircx leaves out voice and video calls.";

#[tauri::command]
pub async fn call_settings() -> Result<CallSettings, String> {
    Err(NO_CALLS.into())
}

#[tauri::command]
pub async fn set_call_settings() -> Result<(), String> {
    Err(NO_CALLS.into())
}

#[tauri::command]
pub async fn verified_people() -> Result<Vec<VerifiedPerson>, String> {
    Ok(Vec::new())
}

#[tauri::command]
pub async fn forget_verified() -> Result<(), String> {
    Err(NO_CALLS.into())
}

#[tauri::command]
pub async fn verify_call_peer() -> Result<(), String> {
    Err(NO_CALLS.into())
}

/// Nothing rings, so there is nothing to keep quiet.
#[tauri::command]
pub async fn set_ring_rules() -> Result<(), String> {
    Ok(())
}

#[tauri::command]
pub async fn list_audio_devices() -> Result<AudioDevices, String> {
    Err(NO_CALLS.into())
}

#[tauri::command]
pub async fn list_cameras() -> Result<Vec<MediaDevice>, String> {
    Err(NO_CALLS.into())
}

#[tauri::command]
pub async fn set_call_camera() -> Result<(), String> {
    Err(NO_CALLS.into())
}

#[tauri::command]
pub async fn watch_call_video() -> Result<u32, String> {
    Err(NO_CALLS.into())
}

#[tauri::command]
pub async fn unwatch_call_video() -> Result<(), String> {
    Ok(())
}

#[tauri::command]
pub async fn test_microphone() -> Result<(), String> {
    Err(NO_CALLS.into())
}

#[tauri::command]
pub async fn stop_microphone_test() -> Result<(), String> {
    Ok(())
}

/// No calls to list, which is not an error.
#[tauri::command]
pub async fn list_calls() -> Result<Vec<Call>, String> {
    Ok(Vec::new())
}

#[tauri::command]
pub async fn start_call() -> Result<Call, String> {
    Err(NO_CALLS.into())
}

#[tauri::command]
pub async fn accept_call() -> Result<(), String> {
    Err(NO_CALLS.into())
}

#[tauri::command]
pub async fn decline_call() -> Result<(), String> {
    Err(NO_CALLS.into())
}

#[tauri::command]
pub async fn hang_up() -> Result<(), String> {
    Err(NO_CALLS.into())
}

#[tauri::command]
pub async fn hold_call() -> Result<(), String> {
    Err(NO_CALLS.into())
}

#[tauri::command]
pub async fn set_call_muted() -> Result<(), String> {
    Err(NO_CALLS.into())
}

#[tauri::command]
pub async fn list_voice_rooms() -> Result<Vec<VoiceRoom>, String> {
    Ok(Vec::new())
}

#[tauri::command]
pub async fn set_channel_voice() -> Result<(), String> {
    Err(NO_CALLS.into())
}

#[tauri::command]
pub async fn join_voice_room() -> Result<(), String> {
    Err(NO_CALLS.into())
}

#[tauri::command]
pub async fn leave_voice_room() -> Result<(), String> {
    Ok(())
}

#[tauri::command]
pub async fn set_room_muted() -> Result<(), String> {
    Ok(())
}

#[tauri::command]
pub async fn set_room_deafened() -> Result<(), String> {
    Ok(())
}

#[tauri::command]
pub async fn set_room_camera() -> Result<(), String> {
    Ok(())
}
