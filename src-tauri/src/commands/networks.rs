//! Configuring networks and connecting to them: save, register, remove, connect, the certificate and the probe.

use super::*;

#[tauri::command]
pub async fn list_network_configs(app: State<'_, App>) -> Result<Vec<NetworkConfig>, String> {
    app.store().list_networks().map_err(describe)
}

#[tauri::command]
pub async fn save_network(app: State<'_, App>, config: NetworkConfig) -> Result<NetworkId, String> {
    app.save_network(config).await
}

#[tauri::command]
pub async fn register_account(
    app: State<'_, App>,
    network: NetworkId,
    account: String,
    password: String,
    email: String,
) -> Result<(), String> {
    let mut config = app
        .store()
        .list_networks()
        .map_err(describe)?
        .into_iter()
        .find(|config| config.id.as_ref() == Some(&network))
        .ok_or_else(|| "That network is no longer configured — add it again".to_string())?;
    validate_registration(&config, &account, &password, &email)?;

    app.ask(&network, |reply| SessionCommand::RegisterAccount {
        account: account.clone(),
        password: password.clone(),
        email,
        reply,
    })
    .await??;

    config.sasl = Some(SaslConfig {
        mechanism: SaslMechanism::Plain,
        account,
        password: Some(password),
    });
    app.save_network(config).await.map(|_| ()).map_err(|error| {
        format!(
            "Registration was sent, but the SASL password could not be saved: {error}. Save it in this network's settings before reconnecting."
        )
    })
}

/// What can be judged before the session sees it. Whether the network takes a
/// registration at all, and whether it wants an email, is the session's to
/// answer — it is what holds the negotiated capability.
///
/// Verified TLS is required of every network rather than of Libera alone. A
/// registration puts a password and an address on the wire, and a connection
/// nothing authenticates is one where somebody else may be reading them.
pub(super) fn validate_registration(
    config: &NetworkConfig,
    account: &str,
    password: &str,
    email: &str,
) -> Result<(), String> {
    if !config.tls || !config.tls_verify {
        return Err(format!(
            "Registering on {} needs verified TLS — enable TLS and certificate verification first",
            config.host
        ));
    }
    if account.trim().is_empty() {
        return Err("Enter the account name to register".into());
    }
    if password.is_empty() {
        return Err("Enter a password for the account".into());
    }
    if password.chars().any(char::is_whitespace) {
        return Err("The password cannot contain spaces — choose another password".into());
    }
    // Empty is not an error here: a server that does not ask for an address is
    // the common case, and the session refuses an empty one where it does.
    if !email.is_empty() && (!email.contains('@') || email.chars().any(char::is_whitespace)) {
        return Err("Enter a complete email address without spaces".into());
    }
    Ok(())
}

#[tauri::command]
pub async fn remove_network(app: State<'_, App>, network: NetworkId) -> Result<(), String> {
    app.remove_network(&network).await
}

#[tauri::command]
pub async fn connect_network(app: State<'_, App>, network: NetworkId) -> Result<(), String> {
    app.connect(&network).await
}

#[tauri::command]
pub async fn disconnect_network(
    app: State<'_, App>,
    network: NetworkId,
    quit_message: Option<String>,
) -> Result<(), String> {
    app.disconnect(&network, quit_message).await
}

/// The SHA-256 of a certificate file, for the user to register with their
/// account service before SASL EXTERNAL can authenticate them.
///
/// Read here rather than in the frontend because the frontend has no way to
/// read a file, and should not: the path is one the user chose in a dialog and
/// the fingerprint is the only part of the file this window ever sees.
#[tauri::command]
pub async fn certificate_fingerprint(path: String) -> Result<String, String> {
    // `NetError`'s own sentences are written for a reader — they name the file
    // and which half of it is missing — so there is nothing to translate.
    ircx_net::certificate_fingerprint(std::path::Path::new(&path))
        .map_err(|reason| reason.to_string())
}

/// Appends the window's instrument lines to the file `IRCX_PROBE` names.
///
/// The one command in this file whose error is not written for a user: nothing
/// user-facing reaches it. `src/lib/probe.ts` is compiled out of a build that
/// did not ask for it, so in the app anybody runs this is never called, and a
/// build that does ask and is run without the variable gets the refusal below
/// once and stops.
///
/// A file rather than stdout because WebKitGTK writes no console message
/// anywhere this process can see: `enable-write-console-messages-to-stdout` is
/// off and wry never turns it on, so a release window has no other way to say
/// anything. #508.
#[tauri::command]
pub async fn probe(lines: Vec<String>) -> Result<(), String> {
    let path = std::env::var("IRCX_PROBE").map_err(|_| "IRCX_PROBE names no file".to_string())?;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|reason| format!("{path}: {reason}"))?;
    let mut out = String::new();
    for line in lines {
        out.push_str(&line);
        out.push('\n');
    }
    std::io::Write::write_all(&mut file, out.as_bytes())
        .map_err(|reason| format!("{path}: {reason}"))
}
