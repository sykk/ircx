//! A notification rule: handed each message as it arrives, answering whether
//! it is worth interrupting you for. It cannot send, it cannot fetch, and
//! there is nothing it can answer to make a message quiet — see
//! docs/plugins.md for why.

// The generated bindings pass a whole record as separate arguments.
#![allow(clippy::too_many_arguments)]

wit_bindgen::generate!({ path: "../../../crates/ircx-plugin/wit", world: "plugin" });

/// Who counts as a build bot.
const BOTS: [&str; 3] = ["buildbot", "ci", "drone"];
/// The words that mean something broke.
const BROKEN: [&str; 4] = ["fail", "failed", "failing", "broke"];

struct Deploys;

impl Guest for Deploys {
    fn notify(batch: Batch) -> Result<Vec<String>, String> {
        Ok(batch
            .messages
            .into_iter()
            .filter(|message| {
                BOTS.contains(&message.nick.to_lowercase().as_str()) && says_broken(&message.text)
            })
            .map(|message| message.id)
            .collect())
    }

    // Deploys declares no commands and no annotator, so ircx never calls
    // these. Every plugin has all three hooks; plugin.json says which ones it
    // uses.
    fn run_command(_request: CommandRequest) -> Result<Option<String>, String> {
        Err("Deploys adds no commands.".into())
    }

    fn annotate(_batch: Batch) -> Result<Vec<Note>, String> {
        Ok(Vec::new())
    }
}

/// Whether any whole word of `text` is one of [`BROKEN`], ignoring case.
fn says_broken(text: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric())
        .any(|word| BROKEN.contains(&word.to_lowercase().as_str()))
}

export!(Deploys);
