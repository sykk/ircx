//! The transfer commands in a build without DCC.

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
