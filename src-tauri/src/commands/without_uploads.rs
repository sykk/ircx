//! The upload commands in a build without uploads. They stay registered, so the
//! window calls the same commands in every build: there is no provider, and
//! anything that would save one or send a file says why it cannot.

use super::*;

const NO_UPLOADS: &str = "This build of ircx leaves out uploads.";

#[tauri::command]
pub async fn get_upload_provider() -> Result<Option<UploadProvider>, String> {
    Ok(None)
}

#[tauri::command]
pub async fn save_upload_provider() -> Result<(), String> {
    Err(NO_UPLOADS.into())
}

/// Nothing is configured to remove, so this is already done.
#[tauri::command]
pub async fn remove_upload_provider() -> Result<(), String> {
    Ok(())
}

#[tauri::command]
pub async fn describe_uploads() -> Result<Vec<FileToUpload>, String> {
    Err(NO_UPLOADS.into())
}

#[tauri::command]
pub async fn upload_file() -> Result<UploadedFile, String> {
    Err(NO_UPLOADS.into())
}
