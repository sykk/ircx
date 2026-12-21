//! Settings: themes, highlights, idle and away, hushed nicks, mutes, ignores, MONITOR and the tray.

use super::*;

/// The themes directory, read whole. Themes install by being copied in, so
/// there is nothing to register and nothing to keep in sync.
#[tauri::command]
pub async fn list_themes(app: tauri::AppHandle) -> Result<Vec<ThemeSource>, String> {
    let directory = crate::themes::directory(&app)?;
    crate::themes::read(&directory)
}

/// `source` is the folder the user picked, holding the author's `theme.json`
/// and `theme.css`. Answers with the id it installed under, which the window
/// then selects; the directory watcher is what puts it in the list.
#[tauri::command]
pub async fn install_theme(app: tauri::AppHandle, source: String) -> Result<String, String> {
    let directory = crate::themes::directory(&app)?;
    crate::themes::install(&directory, std::path::Path::new(&source))
}

/// A theme the reader made in the window, written beside the installed ones.
/// Answers with the id it was saved under.
#[tauri::command]
pub async fn save_theme(app: tauri::AppHandle, theme: ThemeSource) -> Result<String, String> {
    let directory = crate::themes::directory(&app)?;
    crate::themes::save(&directory, &theme)
}

/// Where themes live, so the window can offer to open it. A path rather than
/// the opening itself: the frontend already reaches the opener plugin for
/// everything else it shows somebody.
#[tauri::command]
pub async fn themes_directory(app: tauri::AppHandle) -> Result<String, String> {
    Ok(crate::themes::directory(&app)?
        .to_string_lossy()
        .into_owned())
}

/// The words that raise a conversation beside the reader's nickname.
#[tauri::command]
pub async fn highlight_words(app: State<'_, App>) -> Result<Vec<String>, String> {
    app.store().highlight_words().map_err(describe)
}

/// Replaces the list, and tells every connected network so the change counts
/// from the next message rather than the next launch.
#[tauri::command]
pub async fn set_highlight_words(app: State<'_, App>, words: Vec<String>) -> Result<(), String> {
    app.set_highlight_words(words).await
}

/// After how many idle minutes to say the reader is away, or `null` for never.
///
/// The timer itself is the window's: what counts as the reader being at it is
/// keyboards and pointers, which do not reach this side. What crosses is the
/// answer, through `set_idle`.
#[tauri::command]
pub async fn away_after(app: State<'_, App>) -> Result<Option<u32>, String> {
    app.store().away_after().map_err(describe)
}

#[tauri::command]
pub async fn set_away_after(app: State<'_, App>, minutes: Option<u32>) -> Result<(), String> {
    app.store()
        .set_away_after(minutes.filter(|minutes| *minutes > 0))
        .map_err(describe)
}

#[tauri::command]
pub async fn set_idle(app: State<'_, App>, idle: bool) -> Result<(), String> {
    app.set_idle(idle).await
}

/// The names whose lines never raise the reader — the inverse of the words
/// above, and stored beside them.
#[tauri::command]
pub async fn hushed_nicks(app: State<'_, App>) -> Result<Vec<String>, String> {
    app.store().hushed_nicks().map_err(describe)
}

#[tauri::command]
pub async fn set_hushed_nicks(app: State<'_, App>, nicks: Vec<String>) -> Result<(), String> {
    app.set_hushed_nicks(nicks).await
}

/// Everything the reader has muted, with the network named.
#[tauri::command]
pub async fn muted_conversations(app: State<'_, App>) -> Result<Vec<MutedConversation>, String> {
    let rows = app.store().muted_conversations().map_err(describe)?;
    Ok(rows
        .into_iter()
        .map(|(network, network_name, target)| MutedConversation {
            network,
            network_name,
            target,
        })
        .collect())
}

/// Mutes a conversation, or the whole network when `target` is `None`.
#[tauri::command]
pub async fn set_muted(
    app: State<'_, App>,
    network: NetworkId,
    target: Option<TargetName>,
    muted: bool,
) -> Result<(), String> {
    app.set_muted(&network, target.as_ref(), muted).await
}

/// Everybody the reader has ignored, with the network named.
#[tauri::command]
pub async fn ignored_people(app: State<'_, App>) -> Result<Vec<IgnoredPerson>, String> {
    let rows = app.store().ignored_people().map_err(describe)?;
    Ok(rows
        .into_iter()
        .map(|(network, network_name, nick)| IgnoredPerson {
            network,
            network_name,
            nick,
        })
        .collect())
}

/// Starts or stops ignoring somebody on one network.
#[tauri::command]
pub async fn set_ignored(
    app: State<'_, App>,
    network: NetworkId,
    nick: String,
    ignored: bool,
) -> Result<(), String> {
    app.set_ignored(&network, &nick, ignored).await
}

#[tauri::command]
pub async fn watched_people(app: State<'_, App>) -> Result<Vec<WatchedPerson>, String> {
    let rows = app.store().watched_people().map_err(describe)?;
    Ok(rows
        .into_iter()
        .map(|(network, network_name, nick)| WatchedPerson {
            network,
            network_name,
            nick,
        })
        .collect())
}

#[tauri::command]
pub async fn set_watched(
    app: State<'_, App>,
    network: NetworkId,
    nick: String,
    watched: bool,
) -> Result<(), String> {
    app.set_watched(&network, &nick, watched).await
}

/// What the close button does, and whether the desktop gave this client an
/// icon for it to do it to.
///
/// `available` is asked of the tray itself rather than remembered, because it
/// is a fact about this session: the same profile on a desktop with no
/// StatusNotifier host gets no icon, and a page that promised one would be
/// offering to hide the window somewhere nothing could bring it back from.
#[tauri::command]
pub async fn tray_settings(
    handle: tauri::AppHandle,
    app: State<'_, App>,
) -> Result<TraySettings, String> {
    Ok(TraySettings {
        close_to_tray: app.close_to_tray(),
        available: crate::tray::available(&handle),
    })
}

#[tauri::command]
pub async fn set_close_to_tray(app: State<'_, App>, hide: bool) -> Result<(), String> {
    app.set_close_to_tray(hide)
}
