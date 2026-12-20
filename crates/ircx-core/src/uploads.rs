//! Moving the upload provider an earlier ircx kept into the Uploads plugin,
//! which ircx now ships in its place.
//!
//! Run at every start, and a no-op once the old provider is gone. Each value
//! goes into the setting that means the same thing, the secret goes from one
//! keyring entry to another without being held anywhere else, and the old
//! provider is forgotten once it has moved.
//!
//! A user who configured uploads had them working in every conversation, so
//! a provider that moves whole is granted everything Uploads asks for: the
//! upgrade should not take away what they had. One that does not move whole
//! (an `http://` address, which the plugin refuses) is granted nothing, and
//! the plugins page shows what is left to fix.

use ircx_store::{LegacyUploadProvider, Store};

use crate::PluginRuntime;

/// What [`move_upload_provider`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Moved {
    /// There was nothing to move, or nowhere to move it to.
    Nothing,
    /// Every value moved, and the plugin was granted what it asks for.
    Whole,
    /// Some values could not move, said here, and the plugin was granted
    /// nothing.
    Partly(Vec<String>),
}

/// Moves the old provider into the settings of the plugin `plugin`.
///
/// An error is one that left everything as it was, such as a keyring that
/// would not take the secret: the next start tries again.
pub fn move_upload_provider(
    store: &Store,
    runtime: &PluginRuntime,
    plugin: &str,
) -> Result<Moved, String> {
    let Some(old) = store
        .legacy_upload_provider()
        .map_err(|error| error.to_string())?
    else {
        return Ok(Moved::Nothing);
    };
    let Some(installed) = runtime
        .installed()
        .into_iter()
        .find(|installed| installed.id() == plugin)
    else {
        return Ok(Moved::Nothing);
    };

    let (values, secret) = settings_for(&old);
    // The secret first: it is the one thing that cannot be typed again from
    // what is on screen, so if it will not move, nothing moves.
    if let Some((key, value)) = secret {
        runtime
            .set_setting(plugin, key, Some(&value))
            .map_err(|error| error.to_string())?;
    }
    let mut refused = Vec::new();
    for (key, value) in values {
        if let Err(error) = runtime.set_setting(plugin, key, Some(&value)) {
            refused.push(error.to_string());
        }
    }
    store
        .forget_legacy_upload_provider()
        .map_err(|error| error.to_string())?;
    if !refused.is_empty() {
        return Ok(Moved::Partly(refused));
    }
    runtime
        .set_grants(plugin, installed.manifest.requests.clone())
        .map_err(|error| error.to_string())?;
    Ok(Moved::Whole)
}

/// One of the plugin's settings, by key, and the value it is given.
type Setting = (&'static str, String);

/// The plugin's settings that say what `old` said: ordinary values, and the
/// secret with the key it belongs under.
fn settings_for(old: &LegacyUploadProvider) -> (Vec<Setting>, Option<Setting>) {
    let shape = match (&old.s3, &old.form, old.post) {
        (Some(_), _, _) => "s3",
        (None, Some(_), _) => "form",
        (None, None, true) => "post",
        (None, None, false) => "put",
    };
    let mut values = vec![
        ("shape", shape.to_owned()),
        ("endpoint", old.endpoint.clone()),
    ];
    if let Some(form) = &old.form {
        values.push(("file-field", form.file_field.clone()));
        let fields: Vec<String> = form
            .fields
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        values.push(("fields", fields.join(", ")));
    }
    if let Some((region, access_key_id)) = &old.s3 {
        values.push(("region", region.clone()));
        values.push(("access-key-id", access_key_id.clone()));
    } else if let Some(header) = old.auth_header.as_deref().filter(|h| !h.is_empty()) {
        values.push(("header", header.to_owned()));
    }
    let secret_key = if old.s3.is_some() {
        "secret-key"
    } else {
        "token"
    };
    let secret = old
        .token
        .clone()
        .filter(|token| !token.is_empty())
        .map(|token| (secret_key, token));
    (values, secret)
}
