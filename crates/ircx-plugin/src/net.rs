//! `make external network requests`: the one host function that waits for
//! something outside the process.

use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;

/// One request a plugin asked for, already checked against its grants.
#[derive(Debug, Clone)]
pub struct FetchRequest {
    pub url: String,
    /// What is left of the plugin's call deadline.
    pub budget: Duration,
}

/// What the host sends back.
#[derive(Debug, Clone, Serialize)]
pub struct Fetched {
    pub body: String,
}

/// How the host makes a request for a plugin.
pub type Fetcher = Arc<dyn Fn(FetchRequest) -> Result<Fetched, String> + Send + Sync>;

/// The fetcher for a host that does not make requests for plugins.
pub fn refuses() -> Fetcher {
    Arc::new(|_| Err("this client is not set up to fetch anything for a plugin".into()))
}

/// The host in an `http` or `https` URL, and nothing else: a plugin granted
/// `example.com` cannot reach a file or a socket by dressing it up as a URL.
pub(crate) fn host_of(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // Credentials in the authority would let `granted.example@evil.test` read
    // as the granted host to anything matching loosely.
    if authority.contains('@') {
        return None;
    }
    let host = authority.split(':').next().unwrap_or_default();
    match host.is_empty() {
        true => None,
        false => Some(host.to_ascii_lowercase()),
    }
}
