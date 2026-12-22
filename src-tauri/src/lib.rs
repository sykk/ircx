mod announce;
mod bundled;
mod commands;
mod events;
mod message_notification;
mod preview;
mod state;
mod themes;
#[cfg(feature = "dcc")]
mod transfers;
mod tray;

use std::sync::Arc;

use ircx_core::{network_for_plugins, PluginLimits, PluginRuntime};
use ircx_store::Store;
use state::App;
use tauri::{Manager, RunEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
use tokio::sync::mpsc;
use tracing::warn;

/// Room for a burst of history to queue while the pump is emitting.
const EVENT_QUEUE: usize = 4_096;

/// What the dev server said about itself, or why it could not be asked.
#[cfg(debug_assertions)]
#[derive(Debug)]
enum DevServer {
    /// Serving this checkout.
    Ours,
    /// Answering, and serving something else — a second checkout on the same
    /// fixed port.
    Theirs(String),
    /// Nothing on the address at all.
    Silent,
    /// Answering but not saying which checkout, or not askable at all.
    Unknown,
}

/// Asks the dev server which checkout it is serving.
#[cfg(debug_assertions)]
fn dev_server(url: &tauri::Url, root: &std::path::Path) -> DevServer {
    use std::io::{Read, Write};
    use std::net::{TcpStream, ToSocketAddrs};
    use std::time::Duration;

    const WAIT: Duration = Duration::from_millis(1500);
    let Some(host) = url.host_str() else {
        return DevServer::Unknown;
    };
    let authority = format!("{host}:{}", url.port().unwrap_or(80));
    let Ok(resolved) = authority.to_socket_addrs() else {
        return DevServer::Unknown;
    };
    let mut stream = match resolved
        .into_iter()
        .find_map(|address| TcpStream::connect_timeout(&address, WAIT).ok())
    {
        Some(stream) => stream,
        None => return DevServer::Silent,
    };
    let _ = stream.set_read_timeout(Some(WAIT));
    let request = format!("GET / HTTP/1.0\r\nHost: {authority}\r\n\r\n");
    if stream.write_all(request.as_bytes()).is_err() {
        return DevServer::Unknown;
    }

    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    // Headers only: stop at the blank line, and never read more than a header
    // block's worth however the other end behaves.
    while head.len() < 16 * 1024 && !head.ends_with(b"\r\n\r\n") {
        match stream.read(&mut byte) {
            Ok(0) | Err(_) => break,
            Ok(_) => head.push(byte[0]),
        }
    }

    let head = String::from_utf8_lossy(&head);
    let named = head.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim()
            .eq_ignore_ascii_case("x-ircx-root")
            .then(|| value.trim().to_string())
    });
    match named {
        None => DevServer::Unknown,
        Some(named) => match same_directory(named.as_ref(), root) {
            true => DevServer::Ours,
            false => DevServer::Theirs(named),
        },
    }
}

/// Compares two paths as directories, so a trailing separator or an unresolved
/// symlink does not read as a different checkout.
#[cfg(debug_assertions)]
fn same_directory(left: &std::path::Path, right: &std::path::Path) -> bool {
    let settle =
        |path: &std::path::Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    settle(left) == settle(right)
}

pub fn run() {
    let context = tauri::generate_context!();

    // A debug build loads the frontend from the dev server named in
    // `tauri.conf.json`, which is the one place that address is written down.
    #[cfg(debug_assertions)]
    if let Some(dev_url) = context.config().build.dev_url.as_ref() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."))
            .to_path_buf();
        match dev_server(dev_url, &root) {
            DevServer::Ours => {}
            DevServer::Silent => {
                eprintln!("ircx: nothing is listening on {dev_url}.");
                eprintln!(
                    "A debug build loads the frontend from the dev server, so the window would \
                     be blank."
                );
                eprintln!("Start it with: npm run tauri dev");
                std::process::exit(1);
            }
            DevServer::Theirs(theirs) => {
                eprintln!("ircx: {dev_url} is serving another checkout.");
                eprintln!("  it is serving: {theirs}");
                eprintln!("  this build is: {}", root.display());
                eprintln!(
                    "The window would come up built from that working tree, connect, and draw a \
                     conversation with none of your changes in it."
                );
                eprintln!(
                    "Stop that dev server, or give this checkout its own port in \
                     src-tauri/tauri.conf.json."
                );
                std::process::exit(1);
            }
            // Started rather than refused: the check not running is not
            // evidence of anything, and blocking on it would make a dev server
            // older than this change look like a broken build.
            DevServer::Unknown => {
                eprintln!("ircx: {dev_url} did not say which checkout it serves; starting anyway.");
            }
        }
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("IRCX_LOG")
                .unwrap_or_else(|_| "ircx=info".into()),
        )
        .init();

    let builder = tauri::Builder::default();
    #[cfg(all(desktop, not(feature = "walk")))]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| {
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
        }
    }));

    // The single-instance plugin must be registered first so it can forward a
    // deep link from the second process into this one.
    let app = builder
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            commands::get_snapshot,
            commands::build_features,
            commands::list_network_configs,
            commands::save_network,
            commands::register_account,
            commands::remove_network,
            commands::connect_network,
            commands::disconnect_network,
            commands::join_channel,
            commands::open_query,
            commands::close_target,
            commands::submit_input,
            commands::list_members,
            commands::load_history,
            commands::load_history_around,
            commands::page_back,
            commands::search_history,
            commands::list_bookmarks,
            commands::set_bookmark,
            commands::set_bookmark_note,
            commands::mark_read,
            commands::set_typing,
            commands::look_up_member,
            commands::load_preview,
            commands::get_draft,
            commands::set_draft,
            commands::list_themes,
            commands::install_theme,
            commands::save_theme,
            commands::themes_directory,
            commands::list_plugins,
            commands::plugin_permissions,
            commands::install_plugin,
            commands::set_plugin_grants,
            commands::remove_plugin,
            commands::set_plugin_setting,
            commands::plugin_actions,
            commands::press_plugin_action,
            commands::cancel_plugin_request,
            commands::archive_summary,
            commands::set_retention,
            commands::highlight_words,
            commands::set_highlight_words,
            commands::away_after,
            commands::set_away_after,
            commands::set_idle,
            commands::hushed_nicks,
            commands::set_hushed_nicks,
            commands::muted_conversations,
            commands::set_muted,
            commands::ignored_people,
            commands::set_ignored,
            commands::watched_people,
            commands::set_watched,
            commands::call_settings,
            commands::set_call_settings,
            commands::list_audio_devices,
            commands::list_cameras,
            commands::test_microphone,
            commands::stop_microphone_test,
            commands::set_call_camera,
            commands::watch_call_video,
            commands::unwatch_call_video,
            commands::list_calls,
            commands::start_call,
            commands::accept_call,
            commands::decline_call,
            commands::hang_up,
            commands::hold_call,
            commands::set_call_muted,
            commands::transfer_settings,
            commands::set_transfer_settings,
            commands::tray_settings,
            commands::set_close_to_tray,
            commands::list_transfers,
            commands::offer_file,
            commands::accept_transfer,
            commands::decline_transfer,
            commands::cancel_transfer,
            commands::export_archive,
            commands::export_profile,
            commands::read_profile,
            message_notification::show_message_notification,
            commands::delete_archive,
            commands::announce,
            commands::certificate_fingerprint,
            commands::probe,
        ])
        .setup(|app| {
            #[cfg(any(target_os = "linux", all(debug_assertions, target_os = "windows")))]
            {
                use tauri_plugin_deep_link::DeepLinkExt;
                app.deep_link().register_all()?;
            }

            let store = match open_store(app.handle()) {
                Ok(store) => Arc::new(store),
                Err(reason) => {
                    say_why_and_quit(app.handle(), reason.as_ref());
                    return Ok(());
                }
            };
            let (events, inbox) = mpsc::channel(EVENT_QUEUE);
            events::pump(app.handle().clone(), inbox);
            themes::watch(app.handle().clone());
            let plugins = open_plugins(app.handle(), &store);
            app.manage(App::new(store, events, plugins));

            // Before the close handler, which asks whether one was built.
            tray::build(app.handle());
            watch_the_close_button(app.handle());

            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move { handle.state::<App>().start().await });
            Ok(())
        })
        .build(context)
        .expect("tauri failed to start");

    app.run(|app, event| {
        if let RunEvent::ExitRequested { .. } = event {
            // A start that never opened an archive never managed one of these.
            if let Some(app) = app.try_state::<App>() {
                tauri::async_runtime::block_on(app.shutdown());
            }
        }
    });
}

/// Makes the close button mean "put ircx away" rather than "end the session".
fn watch_the_close_button(app: &tauri::AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let handle = app.clone();
    let told = std::sync::atomic::AtomicBool::new(false);

    window.on_window_event(move |event| {
        let tauri::WindowEvent::CloseRequested { api, .. } = event else {
            return;
        };
        let Some(app) = handle.try_state::<App>() else {
            return;
        };
        if !app.close_to_tray() || !tray::available(&handle) {
            return;
        }
        api.prevent_close();
        if let Some(window) = handle.get_webview_window("main") {
            let _ = window.hide();
        }
        if !told.swap(true, std::sync::atomic::Ordering::Relaxed) {
            say_where_it_went(&handle);
        }
    });
}

/// One notification, the first time a close hides the window in a run.
fn say_where_it_went(app: &tauri::AppHandle) {
    use tauri_plugin_notification::NotificationExt;

    if let Err(error) = app
        .notification()
        .builder()
        .title("ircx is still running")
        .body("Your connections are up. Open it again from the status icon.")
        .show()
    {
        warn!(%error, "could not say that the window went to the status icon");
    }
}

fn open_store(app: &tauri::AppHandle) -> Result<Store, Box<dyn std::error::Error>> {
    let directory = app.path().app_data_dir()?;
    std::fs::create_dir_all(&directory)?;
    Ok(Store::open(&directory.join("ircx.sqlite3"))?)
}

/// Says why the client cannot start, on screen and on stderr, and ends it once
/// the answer has been read.
fn say_why_and_quit(app: &tauri::AppHandle, reason: &dyn std::error::Error) {
    eprintln!("ircx cannot open its archive.");
    eprintln!("  {reason}");
    eprintln!("Your history is still there and has not been changed.");
    eprintln!("Install the newer ircx to open it.");

    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
    }
    app.dialog()
        .message(format!(
            "{reason}\n\nYour history is still there and has not been changed. \
             Install the newer ircx to open it."
        ))
        .title("ircx cannot open its archive")
        .kind(MessageDialogKind::Error)
        .show(|_| std::process::exit(1));
}

/// The plugin library, or nothing.
fn open_plugins(app: &tauri::AppHandle, store: &Arc<Store>) -> Option<Arc<PluginRuntime>> {
    let directory = app
        .path()
        .app_data_dir()
        .inspect_err(|error| warn!(%error, "could not find the data directory for plugins"))
        .ok()?;
    let fetch = network_for_plugins(tauri::async_runtime::handle().inner().clone());

    PluginRuntime::open(directory.join("plugins"), PluginLimits::default(), fetch)
        .inspect_err(|error| warn!(%error, "starting without plugins"))
        .ok()
        .map(|runtime| runtime.with_secrets(state::plugin_secrets(Arc::clone(store))))
        .inspect(|runtime| bundled::offer(runtime, store))
        .map(Arc::new)
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::{dev_server, same_directory, DevServer};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::path::{Path, PathBuf};

    /// A dev server that names `root`, for one request.
    fn serving(root: Option<PathBuf>) -> (tauri::Url, std::thread::JoinHandle<()>) {
        let socket = TcpListener::bind("127.0.0.1:0").expect("a port to listen on");
        let port = socket.local_addr().expect("its address").port();
        let handle = std::thread::spawn(move || {
            let Ok((mut stream, _)) = socket.accept() else {
                return;
            };
            let mut scratch = [0u8; 1024];
            let _ = stream.read(&mut scratch);
            let header = match root {
                Some(root) => format!("x-ircx-root: {}\r\n", root.display()),
                None => String::new(),
            };
            let _ = stream.write_all(
                format!("HTTP/1.0 200 OK\r\n{header}Content-Length: 0\r\n\r\n").as_bytes(),
            );
        });
        let url = tauri::Url::parse(&format!("http://localhost:{port}/")).expect("a url");
        (url, handle)
    }

    /// #187.
    #[test]
    fn a_hostname_is_resolved_rather_than_waved_through() {
        let root = std::env::current_dir().expect("a working directory");
        let (url, server) = serving(Some(root.clone()));

        assert!(matches!(dev_server(&url, &root), DevServer::Ours));
        let _ = server.join();
    }

    #[test]
    fn a_port_with_nothing_behind_it_is_not_listening() {
        let socket = TcpListener::bind("127.0.0.1:0").expect("a port to listen on");
        let port = socket.local_addr().expect("its address").port();
        drop(socket);
        let url = tauri::Url::parse(&format!("http://localhost:{port}/")).expect("a url");

        assert!(matches!(
            dev_server(&url, Path::new(".")),
            DevServer::Silent
        ));
    }

    /// #233.
    #[test]
    fn another_checkout_is_named_rather_than_served() {
        let (url, server) = serving(Some(PathBuf::from("/somewhere/else")));

        match dev_server(&url, Path::new(".")) {
            DevServer::Theirs(named) => assert_eq!(named, "/somewhere/else"),
            other => panic!("expected the other checkout to be named, got {other:?}"),
        }
        let _ = server.join();
    }

    /// Said rather than guessed: a check that cannot run must not be the reason
    /// the client refuses to start.
    #[test]
    fn a_server_that_says_nothing_about_itself_is_not_refused() {
        let (url, server) = serving(None);

        assert!(matches!(
            dev_server(&url, Path::new(".")),
            DevServer::Unknown
        ));
        let _ = server.join();
    }

    /// A trailing separator is how the dev server writes its root and not how
    /// `CARGO_MANIFEST_DIR` writes it, which would otherwise read as two
    /// different checkouts on every run.
    #[test]
    fn a_trailing_separator_is_the_same_directory() {
        let here = std::env::current_dir().expect("a working directory");
        let trailing = PathBuf::from(format!("{}/", here.display()));

        assert!(same_directory(&trailing, &here));
    }
}
