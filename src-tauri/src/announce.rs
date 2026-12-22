//! Saying something to a screen reader, which the page cannot do for itself.

/// Say `message` to whatever screen reader is listening.
#[cfg(target_os = "linux")]
pub fn say(window: tauri::WebviewWindow, message: String) {
    use gtk::glib::subclass::SignalId;
    use gtk::prelude::*;

    // The accessible belongs to GTK's thread, and a command does not run on it.
    let speaking = window.clone();
    let _ = window.run_on_main_thread(move || {
        let Ok(gtk_window) = speaking.gtk_window() else {
            return;
        };
        let Some(accessible) = gtk_window.accessible() else {
            return;
        };
        // ATK grew this signal in 2.50.
        let Some((signal, _)) = SignalId::parse_name("announcement", accessible.type_(), false)
        else {
            return;
        };
        accessible.emit_with_values(signal, &[message.to_value()]);
    });
}

/// Elsewhere the page's own live regions are heard, so there is nothing to do.
#[cfg(not(target_os = "linux"))]
pub fn say(_window: tauri::WebviewWindow, _message: String) {}
