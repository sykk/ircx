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
