//! Counting a plugin's failures in each hook, and stopping it there after too many.

use super::*;

/// Which on-arrival hook a strike is against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Hook {
    Annotate,
    Notify,
}

impl Hook {
    /// What the plugin was doing, for the one line a broken one gets.
    pub(super) fn doing(self) -> &'static str {
        match self {
            Self::Annotate => "annotate a message",
            Self::Notify => "decide whether a message was worth interrupting you for",
        }
    }

    /// What the host stopped asking it for, in the sentence the user reads.
    pub(super) fn asking_for(self) -> &'static str {
        match self {
            Self::Annotate => "to annotate messages",
            Self::Notify => "what is worth interrupting you for",
        }
    }
}

/// What the console says when a hook is dropped.
pub(super) fn stopped_text(hook: Hook, plugin: &str) -> String {
    format!(
        "The {plugin} plugin failed {HOOK_STRIKES} times in a row, so ircx stopped asking it {}. \
         Install it again from Plugins once it is fixed.",
        hook.asking_for()
    )
}

pub(super) type Strikes = Mutex<HashMap<(Hook, String), u32>>;

/// How many batches in a row this plugin has failed at this hook.
pub(super) fn out(strikes: &Strikes, hook: Hook, plugin: &str) -> u32 {
    strikes
        .lock()
        .map(|held| {
            held.get(&(hook, plugin.to_owned()))
                .copied()
                .unwrap_or_default()
        })
        .unwrap_or(0)
}

/// Records a failed batch and logs the first one, which is the one carrying the
/// failure text.
pub(super) fn strike(
    strikes: &Strikes,
    hook: Hook,
    plugin: &str,
    failure: Option<&Failure>,
) -> bool {
    let Ok(mut held) = strikes.lock() else {
        return false;
    };
    let count = held.entry((hook, plugin.to_owned())).or_insert(0);
    *count += 1;
    if *count == 1 {
        let doing = hook.doing();
        match failure {
            Some(failure) => warn!(%plugin, %failure, "a plugin could not {doing}"),
            None => warn!(%plugin, "the task asking a plugin to {doing} did not finish"),
        }
    }
    *count == HOOK_STRIKES
}

/// Tells the session a hook is finished, so it lands in the server console with
/// the network's other bad news rather than in a log nobody has open.
pub(super) async fn report_stopped(
    inbox: &mpsc::WeakSender<SessionCommand>,
    hook: Hook,
    plugin: &str,
    failure: Option<String>,
) {
    let Some(inbox) = inbox.upgrade() else {
        return;
    };
    let stopped = SessionCommand::PluginStopped {
        text: stopped_text(hook, plugin),
        detail: failure,
    };
    let _ = inbox.send(stopped).await;
}

pub(super) fn strike_cleared(strikes: &Strikes, hook: Hook, plugin: &str) {
    if let Ok(mut held) = strikes.lock() {
        held.remove(&(hook, plugin.to_owned()));
    }
}
