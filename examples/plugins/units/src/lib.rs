//! An annotator: handed each message as it arrives, answering with its own
//! text or with nothing. It cannot send, it cannot fetch, and it cannot change
//! what anybody said — see docs/plugins.md for why.

// The generated bindings pass a whole record as separate arguments.
#![allow(clippy::too_many_arguments)]

wit_bindgen::generate!({ path: "../../../crates/ircx-plugin/wit", world: "plugin" });

struct Units;

impl Guest for Units {
    fn annotate(batch: Batch) -> Result<Vec<Note>, String> {
        Ok(batch
            .messages
            .into_iter()
            .filter_map(|message| {
                let celsius = celsius(&message.text)?;
                Some(Note {
                    message: message.id,
                    text: format!("{celsius} °C"),
                })
            })
            .collect())
    }

    // Units declares no commands and no notification rule, so ircx never
    // calls these. Every plugin has all three hooks; plugin.json says which
    // ones it uses.
    fn run_command(_request: CommandRequest) -> Result<Option<String>, String> {
        Err("Units adds no commands.".into())
    }

    fn notify(_batch: Batch) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }
}

/// The first Fahrenheit temperature in `text`, in whole degrees Celsius: a
/// number, then an optional space and degree sign, then an F that ends a word.
fn celsius(text: &str) -> Option<i64> {
    let chars: Vec<char> = text.chars().collect();
    let mut start = 0;
    while start < chars.len() {
        if let Some((fahrenheit, end)) = number_at(&chars, start) {
            let mut at = end;
            if chars.get(at) == Some(&' ') {
                at += 1;
            }
            if chars.get(at) == Some(&'°') {
                at += 1;
            }
            let ends_word = chars.get(at + 1).is_none_or(|c| !c.is_alphanumeric());
            if chars.get(at) == Some(&'F') && ends_word {
                // Halves round up, as a person reading it aloud would.
                return Some(((fahrenheit - 32.0) * 5.0 / 9.0 + 0.5).floor() as i64);
            }
        }
        start += 1;
    }
    None
}

/// A number starting at `start`: an optional minus, digits, and an optional
/// decimal part. Its value and where it ends.
fn number_at(chars: &[char], start: usize) -> Option<(f64, usize)> {
    let mut end = start;
    if chars.get(end) == Some(&'-') {
        end += 1;
    }
    let digits = end;
    while chars.get(end).is_some_and(char::is_ascii_digit) {
        end += 1;
    }
    if end == digits {
        return None;
    }
    if chars.get(end) == Some(&'.') && chars.get(end + 1).is_some_and(char::is_ascii_digit) {
        end += 1;
        while chars.get(end).is_some_and(char::is_ascii_digit) {
            end += 1;
        }
    }
    let written: String = chars[start..end].iter().collect();
    Some((written.parse().ok()?, end))
}

export!(Units);
