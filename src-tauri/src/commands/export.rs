//! The archive's size and retention, exporting it and the profile, reading a profile back, and deleting the archive.

use super::*;

/// What the archive holds, and what this conversation's rule is.
///
/// `target` is optional because the sheet opens with or without a conversation
/// in front of it, and the network's own rule is worth showing either way.
#[tauri::command]
pub async fn archive_summary(
    app: State<'_, App>,
    network: Option<NetworkId>,
    target: Option<TargetName>,
) -> Result<ArchiveSummary, String> {
    let store = app.store();
    let size = store.archive_size().map_err(describe)?;
    let (network_days, target_days, target_override) = match network.as_deref() {
        None => (None, None, false),
        Some(network) => {
            let network_days = store.retention(network, None).map_err(describe)?.flatten();
            match target.as_deref() {
                None => (network_days, None, false),
                Some(target) => match store.retention(network, Some(target)).map_err(describe)? {
                    Some(days) => (network_days, days, true),
                    None => (network_days, None, false),
                },
            }
        }
    };
    Ok(ArchiveSummary {
        messages: size.messages,
        bytes: size.bytes,
        network_days,
        target_days,
        target_override,
        removed_on_launch: app.pruned_on_launch(),
    })
}

/// `days` of `None` keeps messages forever. `target` of `None` sets the
/// network's own rule rather than an override.
#[tauri::command]
pub async fn set_retention(
    app: State<'_, App>,
    network: NetworkId,
    target: Option<TargetName>,
    days: Option<u32>,
) -> Result<(), String> {
    app.store()
        .set_retention(&network, target.as_deref(), days)
        .map_err(describe)
}

/// Writes the archive to `path` as JSON Lines and answers with how many bytes
/// went, which is the only thing the caller can show that the file itself does
/// not already say.
#[tauri::command]
pub async fn export_archive(
    app: State<'_, App>,
    scope: ArchiveScope,
    path: String,
) -> Result<u64, String> {
    write_export(app.store(), &scope, &path)
}

/// Writes a profile the window has already rendered, and answers with its size
/// for the same reason `export_archive` does. The JSON is built in the frontend,
/// where most of what it describes is kept; only the write needs a process that
/// can reach the path the save dialog gave back.
#[tauri::command]
pub async fn export_profile(path: String, contents: String) -> Result<u64, String> {
    std::fs::write(&path, contents.as_bytes()).map_err(|error| unwritable(&path, &error))?;
    Ok(contents.len() as u64)
}

pub(super) const PROFILE_LIMIT: u64 = 1024 * 1024;

/// Reads no more than a profile can reasonably contain. The file picker is a
/// hint rather than a boundary, so the command still treats the path as
/// untrusted input.
#[tauri::command]
pub async fn read_profile(path: String) -> Result<String, String> {
    read_profile_file(&path)
}

pub(super) fn read_profile_file(path: &str) -> Result<String, String> {
    let file = std::fs::File::open(path)
        .map_err(|error| format!("{path} could not be read: {}", in_words(&error)))?;
    let mut bytes = Vec::new();
    file.take(PROFILE_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("{path} could not be read: {}", in_words(&error)))?;
    if bytes.len() as u64 > PROFILE_LIMIT {
        return Err(format!(
            "{path} is larger than 1 MB. Choose a profile exported by ircx."
        ));
    }
    String::from_utf8(bytes)
        .map_err(|_| format!("{path} is not UTF-8 text. Choose a JSON profile exported by ircx."))
}

/// The export without the Tauri state around it, so a test can aim it at a
/// destination that refuses the write. The sentences below are chosen by
/// `io::ErrorKind`, and a kind built by hand only ever proves the wording —
/// not that the kernel raises that kind here.
pub(super) fn write_export(store: &Store, scope: &ArchiveScope, path: &str) -> Result<u64, String> {
    // Streamed rather than rendered into memory first: "Everything" on an old
    // archive is the whole archive.
    let file = std::fs::File::create(path).map_err(|error| unwritable(path, &error))?;
    let mut out = std::io::BufWriter::new(file);
    match scope {
        ArchiveScope::Conversation { network, target } => store
            .export_target(network, target, &mut out)
            .map_err(|error| gave_up(path, error))?,
        ArchiveScope::Network { network } => store
            .export_network(network, &mut out)
            .map_err(|error| gave_up(path, error))?,
        ArchiveScope::Everything => store
            .export_everything(&mut out)
            .map_err(|error| gave_up(path, error))?,
    }
    // An export short enough to fit in the buffer has not written anything yet,
    // so this is where its one write happens and where it fails. A longer one
    // empties the buffer as it goes and fails above instead. The two paths
    // report through different code and have to say the same thing; the
    // `a_full_disk_*` tests below hold them to it.
    let file = out
        .into_inner()
        .map_err(|error| stopped(path, error.error()))?;
    // Everything is written by the time this runs, so a failure to stat is not
    // an export that stopped and must not be described as one.
    file.metadata()
        .map(|meta| meta.len())
        .map_err(|error| unwritable(path, &error))
}

/// Which file would not take the export, and why.
pub(super) fn unwritable(path: &str, error: &std::io::Error) -> String {
    // Windows answers `File::create` on a directory with `PermissionDenied`
    // rather than `IsADirectory`. The path is what the user picked, so name
    // what it is instead of sending them looking for a permission they lack.
    let reason = if std::path::Path::new(path).is_dir() {
        in_words(&std::io::Error::from(std::io::ErrorKind::IsADirectory))
    } else {
        in_words(error)
    };
    format!("{path} could not be written: {reason}")
}

/// The same, once the file is open and part of the export may be in it.
///
/// "Could not be written" over a file holding a third of the archive sends
/// somebody looking for nothing, while it takes up the room they need to try
/// again — which on a full disk is the room the export itself just used. So a
/// destination with bytes in it is described as what it is.
///
/// Nothing here removes the file. JSON Lines truncates cleanly, so what arrived
/// is readable to the last newline, and on a disk with no room it may be the
/// only part of the archive that got out. Deleting it would also put a second
/// thing that can fail inside the handling of the first.
///
/// **Decided by how far the export got, not by what is on disk.** A file that
/// already existed and was refused has bytes in it too, and they are somebody
/// else's rather than this export's — so only the failures after `File::create`
/// come through here.
pub(super) fn stopped(path: &str, error: &std::io::Error) -> String {
    match std::fs::metadata(path).map(|meta| meta.len()) {
        Ok(bytes) if bytes > 0 => {
            format!("{path} was left part-written: {}", in_words(error))
        }
        _ => unwritable(path, error),
    }
}

/// An export that stops partway stopped for one of two reasons, and only one of
/// them is about the file. The store raises `Io` without knowing which file it
/// was handed a writer for, so the path is put back here; anything else is the
/// archive failing and has nothing to do with where it was going.
pub(super) fn gave_up(path: &str, error: StoreError) -> String {
    match error {
        StoreError::Io(io) => stopped(path, &io),
        archive => describe(archive),
    }
}

/// There is no undo. Whatever asks for this has to have said so.
#[tauri::command]
pub async fn delete_archive(app: State<'_, App>, scope: ArchiveScope) -> Result<(), String> {
    let store = app.store();
    match &scope {
        ArchiveScope::Conversation { network, target } => {
            store.delete_target(network, target).map_err(describe)
        }
        ArchiveScope::Network { network } => {
            store.delete_network_archive(network).map_err(describe)
        }
        ArchiveScope::Everything => store.delete_everything().map_err(describe),
    }
}
