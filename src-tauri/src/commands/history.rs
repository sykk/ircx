//! History from the archive and the server, search, and bookmarks.

use super::*;

#[tauri::command]
pub async fn load_history(
    app: State<'_, App>,
    req: HistoryRequest,
) -> Result<Vec<ChatMessage>, String> {
    app.store().load_history(&req).map_err(describe)
}

#[tauri::command]
pub async fn load_history_around(
    app: State<'_, App>,
    network: NetworkId,
    target: TargetName,
    message_id: String,
    limit: u32,
) -> Result<Vec<ChatMessage>, String> {
    app.store()
        .load_history_around(&network, &target, &message_id, limit)
        .map_err(describe)
}

/// The page behind what the archive holds, from the server. Answers whether
/// another may be behind it, or that the server has not said yet; the messages
/// arrive as `messagesAppended` on their way through the archive, the same as
/// any other history.
///
/// `ask` is the caller's own name for this request, and comes back on the batch
/// that answers it. The answer outlives the deadline this waits on — a reader
/// who gave up and asked again has two of these outstanding, and only the batch
/// says which is which (#540).
#[tauri::command]
pub async fn page_back(
    app: State<'_, App>,
    network: NetworkId,
    target: TargetName,
    from: String,
    msgid: Option<String>,
    ask: String,
) -> Result<PageBackOutcome, String> {
    let answer = app
        .ask_server(&network, |reply| SessionCommand::PageBack {
            target,
            from,
            msgid,
            ask,
            reply,
        })
        .await?;
    // The session says which of the three answers it is; `None` is the round
    // trip's own deadline expiring, which is the one it cannot say.
    Ok(answer.unwrap_or(PageBackOutcome::Waiting))
}

#[tauri::command]
pub async fn search_history(
    app: State<'_, App>,
    req: SearchRequest,
) -> Result<Vec<SearchHit>, String> {
    app.store().search(&req).map_err(describe)
}

#[tauri::command]
pub async fn list_bookmarks(
    app: State<'_, App>,
    network: Option<NetworkId>,
    target: Option<TargetName>,
    limit: u32,
) -> Result<Vec<SearchHit>, String> {
    app.store()
        .bookmarks(network.as_deref(), target.as_deref(), limit)
        .map_err(describe)
}

#[tauri::command]
pub async fn set_bookmark(
    app: State<'_, App>,
    network: NetworkId,
    target: TargetName,
    message_id: String,
    active: bool,
) -> Result<(), String> {
    if app
        .store()
        .set_bookmark(&network, &target, &message_id, active)
        .map_err(describe)?
    {
        Ok(())
    } else {
        Err("That message is no longer in local history.".into())
    }
}

#[tauri::command]
pub async fn set_bookmark_note(
    app: State<'_, App>,
    network: NetworkId,
    target: TargetName,
    message_id: String,
    note: String,
) -> Result<(), String> {
    if app
        .store()
        .set_bookmark_note(&network, &target, &message_id, note.trim())
        .map_err(describe)?
    {
        Ok(())
    } else {
        Err("That bookmark is no longer in local history.".into())
    }
}
