//! The transfer commands in a build without DCC. They stay registered, so the
//! window calls the same commands in every build: the list of transfers is
//! empty, and anything that would start, change or configure one says why it
//! cannot.

use super::*;

const NO_DCC: &str = "This build of ircx leaves out DCC file transfers.";

#[tauri::command]
pub async fn transfer_settings() -> Result<TransferSettings, String> {
    Err(NO_DCC.into())
}

#[tauri::command]
pub async fn set_transfer_settings() -> Result<(), String> {
    Err(NO_DCC.into())
}

#[tauri::command]
pub async fn list_transfers() -> Result<Vec<Transfer>, String> {
    Ok(Vec::new())
}

#[tauri::command]
pub async fn offer_file() -> Result<Transfer, String> {
    Err(NO_DCC.into())
}

#[tauri::command]
pub async fn accept_transfer() -> Result<(), String> {
    Err(NO_DCC.into())
}

#[tauri::command]
pub async fn decline_transfer() -> Result<(), String> {
    Err(NO_DCC.into())
}

#[tauri::command]
pub async fn cancel_transfer() -> Result<(), String> {
    Err(NO_DCC.into())
}
