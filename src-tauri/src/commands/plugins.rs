//! Installing plugins, their permissions and their grants.

use super::*;

#[tauri::command]
pub async fn list_plugins(app: State<'_, App>) -> Result<Vec<InstalledPlugin>, String> {
    app.list_plugins()
}

#[tauri::command]
pub async fn plugin_permissions() -> Result<Vec<PluginPermissionInfo>, String> {
    Ok(ircx_core::describe_permissions())
}

/// `source` is the folder the user picked, which holds the author's
/// `plugin.json` and its one file of code.
#[tauri::command]
pub async fn install_plugin(
    app: State<'_, App>,
    source: String,
) -> Result<InstalledPlugin, String> {
    app.install_plugin(&PathBuf::from(source)).await
}

#[tauri::command]
pub async fn set_plugin_grants(
    app: State<'_, App>,
    plugin: String,
    grants: PluginGrants,
) -> Result<InstalledPlugin, String> {
    app.set_plugin_grants(&plugin, grants).await
}

/// `value` of `None` clears the setting. A secret is written and never read
/// back: the answer says it is set.
#[tauri::command]
pub async fn set_plugin_setting(
    app: State<'_, App>,
    plugin: String,
    key: String,
    value: Option<String>,
) -> Result<InstalledPlugin, String> {
    app.set_plugin_setting(&plugin, &key, value).await
}

#[tauri::command]
pub async fn plugin_actions(app: State<'_, App>) -> Result<Vec<ComposerAction>, String> {
    app.plugin_actions()
}

/// `files` are what the user picked in the dialogue the composer opened, or
/// dropped on it, and only for an action that picks files. They are checked
/// to be files here, and the plugin is handed them by handle, never by path.
#[tauri::command]
pub async fn press_plugin_action(
    app: State<'_, App>,
    network: NetworkId,
    target: TargetName,
    plugin: String,
    action: String,
    files: Vec<String>,
) -> Result<CommandOutcome, String> {
    let mut picked = Vec::with_capacity(files.len());
    for file in files {
        let path = PathBuf::from(&file);
        match std::fs::metadata(&path) {
            Ok(meta) if meta.is_file() => picked.push(path),
            Ok(_) => {
                return Err(format!(
                    "{file} is a folder, and only files can be handed to a plugin"
                ))
            }
            Err(error) => return Err(format!("{file} could not be read: {}", in_words(&error))),
        }
    }
    app.ask(&network, |reply| SessionCommand::PressAction {
        target,
        plugin,
        action,
        files: picked,
        reply,
    })
    .await
}

#[tauri::command]
pub async fn cancel_plugin_request(
    app: State<'_, App>,
    network: NetworkId,
    id: String,
) -> Result<(), String> {
    let id = id
        .parse()
        .map_err(|_| "that is not a request ircx started".to_string())?;
    app.tell(&network, SessionCommand::CancelPluginRequest { id })
        .await
}

#[tauri::command]
pub async fn remove_plugin(app: State<'_, App>, plugin: String) -> Result<(), String> {
    app.remove_plugin(&plugin).await
}
