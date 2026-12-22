//! Voice and video calls and their settings.

use super::*;

/// How calls reach the other side. The TURN password is never read back.
#[tauri::command]
pub async fn call_settings(app: State<'_, App>) -> Result<CallSettings, String> {
    app.store().call_settings().map_err(describe)
}

#[tauri::command]
pub async fn set_call_settings(app: State<'_, App>, settings: CallSettings) -> Result<(), String> {
    if let Some(why) = refuse_save(&settings) {
        return Err(why);
    }
    app.store().save_call_settings(&settings).map_err(describe)
}

/// What is wrong with these settings, in words, or `None`.
fn refuse_save(settings: &CallSettings) -> Option<String> {
    if let Some(stun) = &settings.stun {
        if !has_scheme(stun, &["stun:", "stuns:"]) {
            return Some(format!(
                "\"{stun}\" is not a STUN server. It should start with stun: or stuns:"
            ));
        }
    }
    match &settings.turn {
        Some(turn) => {
            if !has_scheme(&turn.url, &["turn:", "turns:"]) {
                return Some(format!(
                    "\"{}\" is not a TURN server. It should start with turn: or turns:",
                    turn.url
                ));
            }
            if turn.username.trim().is_empty() {
                return Some("A TURN server needs a username".into());
            }
            None
        }
        None if settings.relay_only => {
            Some("Relaying every call needs a TURN server to relay through".into())
        }
        None => None,
    }
}

/// Whether `url` names one of `schemes` and something after it.
fn has_scheme(url: &str, schemes: &[&str]) -> bool {
    let url = url.trim();
    schemes.iter().any(|scheme| {
        url.get(..scheme.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
            && url.len() > scheme.len()
    })
}

#[cfg(test)]
mod tests {
    use ircx_ipc::{CallSettings, TurnServer};

    use super::refuse_save;

    fn turn(url: &str, username: &str) -> Option<TurnServer> {
        Some(TurnServer {
            url: url.into(),
            username: username.into(),
            password: None,
        })
    }

    #[test]
    fn nothing_set_is_fine() {
        assert_eq!(refuse_save(&CallSettings::default()), None);
    }

    #[test]
    fn servers_must_say_what_they_are() {
        let stun = |url: &str| CallSettings {
            stun: Some(url.into()),
            ..CallSettings::default()
        };
        assert_eq!(refuse_save(&stun("stun:stun.example.org:3478")), None);
        assert_eq!(refuse_save(&stun("STUNS:stun.example.org")), None);
        assert!(refuse_save(&stun("stun.example.org")).is_some());
        assert!(refuse_save(&stun("stun:")).is_some());

        let relay = |url: &str, username: &str| CallSettings {
            turn: turn(url, username),
            ..CallSettings::default()
        };
        assert_eq!(refuse_save(&relay("turns:turn.example.org", "sykk")), None);
        assert!(refuse_save(&relay("stun:turn.example.org", "sykk")).is_some());
        assert!(refuse_save(&relay("turn:turn.example.org", " ")).is_some());
    }

    #[test]
    fn relaying_everything_needs_a_relay() {
        let settings = CallSettings {
            relay_only: true,
            ..CallSettings::default()
        };
        assert!(refuse_save(&settings).is_some());

        let settings = CallSettings {
            relay_only: true,
            turn: turn("turn:turn.example.org", "sykk"),
            ..CallSettings::default()
        };
        assert_eq!(refuse_save(&settings), None);
    }
}
