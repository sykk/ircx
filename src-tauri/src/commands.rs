use std::io::Read;
#[cfg(feature = "dcc")]
use std::path::Path;
use std::path::PathBuf;

use ircx_core::SessionCommand;
use ircx_ipc::{
    AppSnapshot, ArchiveScope, ArchiveSummary, Attachment, BuildFeatures, ChatMessage,
    CommandOutcome, ComposerAction, FileToUpload, HistoryRequest, IgnoredPerson, InstalledPlugin,
    Member, MutedConversation, NetworkConfig, NetworkId, PageBackOutcome, PluginGrants,
    PluginPermissionInfo, Query, SaslConfig, SaslMechanism, SearchHit, SearchRequest, TargetName,
    ThemeSource, Transfer, TransferSettings, TraySettings, UploadProvider, UploadedFile,
    WatchedPerson,
};
use ircx_store::{in_words, Store, StoreError};
use tauri::State;

use crate::state::{describe, App};

mod export;
mod history;
mod messages;
mod networks;
mod plugins;
mod settings;
#[cfg(feature = "dcc")]
mod transfers;
#[cfg(not(feature = "dcc"))]
#[path = "commands/without_dcc.rs"]
mod transfers;
#[cfg(feature = "uploads")]
mod uploads;
#[cfg(not(feature = "uploads"))]
#[path = "commands/without_uploads.rs"]
mod uploads;

pub use self::export::*;
pub use self::history::*;
pub use self::messages::*;
pub use self::networks::*;
pub use self::plugins::*;
pub use self::settings::*;
pub use self::transfers::*;
pub use self::uploads::*;

#[tauri::command]
pub async fn get_snapshot(app: State<'_, App>) -> Result<AppSnapshot, String> {
    app.snapshot().await
}

/// What this build was compiled with, so the window can hide the settings
/// pages, panels and buttons of a feature it leaves out.
#[tauri::command]
pub async fn build_features() -> Result<BuildFeatures, String> {
    Ok(BuildFeatures {
        dcc: cfg!(feature = "dcc"),
        uploads: cfg!(feature = "uploads"),
    })
}

#[cfg(test)]
mod tests {
    use std::io::{Error, ErrorKind};

    use ircx_ipc::{
        ArchiveScope, ChatMessage, Delivery, EncryptionState, MessageKind, MessageSource,
        NetworkConfig, Sender,
    };
    use ircx_store::Store;

    use super::{
        gave_up, read_profile_file, stopped, unwritable, validate_registration, write_export,
        StoreError, PROFILE_LIMIT,
    };

    fn libera() -> NetworkConfig {
        NetworkConfig {
            id: Some("libera".into()),
            name: "Libera.Chat".into(),
            host: "irc.libera.chat".into(),
            port: 6697,
            tls: true,
            tls_verify: true,
            socks5_proxy: None,
            client_certificate: None,
            nick: "sable".into(),
            alt_nicks: Vec::new(),
            username: "sable".into(),
            realname: "sable".into(),
            sasl: None,
            connect_commands: Vec::new(),
            autojoin: Vec::new(),
            auto_connect: true,
            quit_message: None,
            part_message: None,
            away_message: None,
        }
    }

    #[test]
    fn registration_requires_verified_tls_of_every_network() {
        let mut config = libera();
        assert!(
            validate_registration(&config, "sable", "correct-horse", "private@example.com").is_ok()
        );

        config.tls_verify = false;
        assert!(
            validate_registration(&config, "sable", "correct-horse", "private@example.com")
                .unwrap_err()
                .contains("verified TLS")
        );

        // The host is no longer the question it was. Whether a network takes a
        // registration is the capability's answer, and the session is what
        // holds that; a name checked here would refuse servers that do.
        config = libera();
        config.host = "irc.example.com".into();
        assert!(
            validate_registration(&config, "sable", "correct-horse", "private@example.com").is_ok()
        );
    }

    #[test]
    fn registration_rejects_values_no_service_can_parse() {
        let config = libera();

        assert!(
            validate_registration(&config, "sable", "two words", "private@example.com")
                .unwrap_err()
                .contains("cannot contain spaces")
        );
        assert!(
            validate_registration(&config, "sable", "correct-horse", "not-an-email")
                .unwrap_err()
                .contains("complete email address")
        );
        // Empty is not malformed. A server that never asks for an address is
        // the ordinary case, and the session refuses an empty one where the
        // capability says it is required.
        assert!(validate_registration(&config, "sable", "correct-horse", "").is_ok());
    }

    #[test]
    fn a_refused_folder_says_what_to_do_about_it() {
        let said = unwritable(
            "/srv/backups/ircx.jsonl",
            &Error::from(ErrorKind::PermissionDenied),
        );
        assert_eq!(
            said,
            "/srv/backups/ircx.jsonl could not be written: there is no permission to write there"
        );
    }

    /// The walk that found this met it as "could not write the export: Broken
    /// pipe (os error 32)" — no file named, because the store never knew one.
    #[test]
    fn a_write_that_stops_partway_names_the_file_it_was_going_to() {
        let said = gave_up(
            "/tmp/pipe.jsonl",
            StoreError::Io(Error::from(ErrorKind::BrokenPipe)),
        );
        assert_eq!(
            said,
            "/tmp/pipe.jsonl could not be written: whatever was reading it stopped"
        );
    }

    /// The archive failing is not the file failing, and naming the file for it
    /// would send the reader to the wrong place.
    #[test]
    fn an_archive_that_fails_is_not_reported_against_the_file() {
        let said = gave_up(
            "/tmp/x.jsonl",
            StoreError::SchemaTooNew {
                found: 9,
                supported: 4,
            },
        );
        assert!(!said.contains("/tmp/x.jsonl"), "said {said}");
        assert!(said.contains("newer version of ircx"), "said {said}");
    }

    #[test]
    fn a_profile_is_read_as_text() {
        let room = tempfile::tempdir().expect("a temporary directory");
        let path = room.path().join("profile.json");
        std::fs::write(&path, br#"{"format":"ircx-profile","version":1}"#)
            .expect("write the profile");

        assert_eq!(
            read_profile_file(path.to_str().expect("a UTF-8 path")).unwrap(),
            r#"{"format":"ircx-profile","version":1}"#
        );
    }

    #[test]
    fn a_profile_over_one_megabyte_is_refused() {
        let room = tempfile::tempdir().expect("a temporary directory");
        let path = room.path().join("profile.json");
        std::fs::write(&path, vec![b'x'; PROFILE_LIMIT as usize + 1]).expect("write the profile");

        let error = read_profile_file(path.to_str().expect("a UTF-8 path")).unwrap_err();
        assert!(error.contains("larger than 1 MB"), "said {error}");
    }

    #[test]
    fn a_profile_that_is_not_text_is_refused_in_words() {
        let room = tempfile::tempdir().expect("a temporary directory");
        let path = room.path().join("profile.json");
        std::fs::write(&path, [0xff, 0xfe]).expect("write the profile");

        let error = read_profile_file(path.to_str().expect("a UTF-8 path")).unwrap_err();
        assert!(error.contains("not UTF-8 text"), "said {error}");
    }

    /// `BufWriter::new`'s capacity, which decides which of the two error paths
    /// a refused export takes. Not a guarantee std makes, so the two tests
    /// below check where they land rather than assuming it.
    const BUFFER: usize = 8 * 1024;

    fn archived(index: usize) -> ChatMessage {
        ChatMessage {
            id: format!("old-{index}"),
            network: "scripted".into(),
            target: "#measure".into(),
            kind: MessageKind::Privmsg,
            sender: Sender {
                nick: "talker".into(),
                user: None,
                host: None,
                account: None,
                is_self: false,
            },
            timestamp: format!("2026-01-01T00:00:{:02}Z", index % 60),
            timestamp_is_local: false,
            text: format!("something said a while ago, number {index}"),
            tags: Vec::new(),
            reply_to: None,
            batch: None,
            delivery: Delivery::Delivered,
            attachments: Vec::new(),
            encryption: EncryptionState::Plaintext,
            raw: String::new(),
            source: MessageSource::Live,
            via: None,
            id_is_local: false,
            reactions: Vec::new(),
            annotations: Vec::new(),
            raised_by: Vec::new(),
            redacted_by: None,
        }
    }

    fn stocked(messages: usize) -> Store {
        let store = Store::open_in_memory().expect("an archive");
        let held: Vec<ChatMessage> = (0..messages).map(archived).collect();
        store.append_messages(&held).expect("fill the archive");
        store
    }

    /// How much this archive exports to, which is what says whether the
    /// `BufWriter` empties while the export runs or only at the end of it.
    fn exported(store: &Store) -> usize {
        let mut out = Vec::new();
        store.export_everything(&mut out).expect("the export runs");
        out.len()
    }

    /// A disk that is full raises `ENOSPC`; this asserts it arrives as
    /// `StorageFull` rather than proving only the wording from a constructed
    /// error kind.
    ///
    /// `/dev/full` answers every write with `ENOSPC`. This is the export short
    /// enough that all of it is still in the buffer when the file is closed, so
    /// the first write of the run is also the last and it fails at
    /// `into_inner`.
    #[test]
    #[cfg(target_os = "linux")]
    fn a_full_disk_refusing_the_last_write_says_the_disk_is_full() {
        let store = stocked(1);
        assert!(exported(&store) < BUFFER, "this export empties the buffer");

        let said = write_export(&store, &ArchiveScope::Everything, "/dev/full")
            .expect_err("a full disk cannot take the export");
        assert_eq!(said, "/dev/full could not be written: the disk is full");
    }

    /// The other half of the same fault, which is the one a real disk filling
    /// mid-export takes: the buffer empties while `export_everything` is still
    /// walking rows, so the error comes back through `gave_up` rather than
    /// `into_inner`. Both have to say the same thing.
    #[test]
    #[cfg(target_os = "linux")]
    fn a_full_disk_refusing_a_write_partway_says_the_same_thing() {
        let store = stocked(200);
        assert!(exported(&store) > BUFFER, "this export fits in the buffer");

        let said = write_export(&store, &ArchiveScope::Everything, "/dev/full")
            .expect_err("a full disk cannot take the export");
        assert_eq!(said, "/dev/full could not be written: the disk is full");
    }

    /// A disk that genuinely fills, which `/dev/full` is not: that refuses
    /// every byte, where a real one takes what fits and stops. What the two
    /// cannot both answer is what the failure leaves behind.
    ///
    /// `IRCX_SMALL_DISK` is a directory on a filesystem smaller than the export
    /// — a tmpfs in a user namespace needs no privileges:
    ///
    /// ```text
    /// unshare --user --map-root-user --mount sh -c '
    ///   mkdir -p /tmp/smallfs && mount -t tmpfs -o size=8M tmpfs /tmp/smallfs
    ///   IRCX_SMALL_DISK=/tmp/smallfs cargo test -p ircx --lib -- \
    ///     --ignored --nocapture a_disk_that_fills'
    /// ```
    #[test]
    #[ignore = "needs IRCX_SMALL_DISK on a filesystem smaller than the export"]
    #[cfg(target_os = "linux")]
    fn a_disk_that_fills_partway_through_an_export() {
        let room = std::env::var("IRCX_SMALL_DISK").expect("IRCX_SMALL_DISK names a small disk");
        let path = format!("{room}/export-everything.jsonl");
        let store = stocked(50_000);
        let wanted = exported(&store);

        let said = write_export(&store, &ArchiveScope::Everything, &path)
            .expect_err("the disk is too small to take the export");

        let left = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
        println!();
        println!("  the export wanted {wanted} bytes");
        println!("  it said: {said}");
        println!("  it left {left} bytes at {path}");

        assert_eq!(
            said,
            format!("{path} was left part-written: the disk is full")
        );
        assert!(left > 0, "nothing was written before it stopped");
        assert!(left < wanted as u64, "the whole export fitted after all");
    }

    /// The sentence above needs a disk that fills to reach it, and this reaches
    /// the same branch without one: a destination that already holds bytes when
    /// the export gives up.
    #[test]
    fn a_destination_holding_part_of_the_export_says_so() {
        let room = tempfile::tempdir().expect("a temp directory");
        let half = room.path().join("export-everything.jsonl");
        std::fs::write(&half, b"{\"id\":\"the part that got there\"}\n").expect("a partial export");

        let said = stopped(
            half.to_str().expect("a path"),
            &Error::from(ErrorKind::StorageFull),
        );

        assert_eq!(
            said,
            format!("{} was left part-written: the disk is full", half.display())
        );
    }

    /// Nothing arrived, so there is nothing to go and look at. An empty file is
    /// the `mkfifo` walk's case — the pipe exists and holds nothing — and a
    /// missing one is a destination that was never opened.
    #[test]
    fn a_destination_holding_nothing_says_it_could_not_be_written() {
        let room = tempfile::tempdir().expect("a temp directory");
        let empty = room.path().join("export-everything.jsonl");
        std::fs::write(&empty, b"").expect("an empty file");
        let missing = room.path().join("never-opened.jsonl");

        for path in [&empty, &missing] {
            let said = stopped(
                path.to_str().expect("a path"),
                &Error::from(ErrorKind::StorageFull),
            );
            assert_eq!(
                said,
                format!("{} could not be written: the disk is full", path.display())
            );
        }
    }

    /// **The frame is decided by how far the export got, not by what is on
    /// disk.** A folder has a size, and so does a file that already existed and
    /// was refused — in both the bytes are somebody else's. Deciding by the
    /// destination alone would report this one as part-written and send the
    /// reader looking for an export inside their own directory.
    #[test]
    fn a_refused_destination_that_already_had_bytes_is_not_part_written() {
        let room = tempfile::tempdir().expect("a temp directory");

        let said = write_export(
            &stocked(1),
            &ArchiveScope::Everything,
            room.path().to_str().expect("a path"),
        )
        .expect_err("a folder cannot take the export");

        assert!(
            said.ends_with("that is a folder, not a file"),
            "said {said}"
        );
        assert!(!said.contains("part-written"), "said {said}");
    }
}
