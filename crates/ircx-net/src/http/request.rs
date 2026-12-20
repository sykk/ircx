//! A request a plugin asked for: any method, its own headers, and a body that
//! may be a file the user picked, sent while the host reports how far it got.
//!
//! Still not a general client. One request per connection, no redirects
//! followed, no cookies, no compression. What it adds over a fetch is a body,
//! the method and headers, and a different idea of time: a fetch has to be
//! done by a deadline, and an upload of a large file cannot be, so this one
//! gives up only when the far end stops moving for [`RequestPolicy::idle`].
//!
//! The answer is handed back whatever its status. A 403 from storage is
//! something the plugin reads and explains, not a transport failure.

use std::path::PathBuf;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::time::timeout;

use super::{connect, fill, read_chunked, single_line, HttpError, Target, MAX_HEAD_BYTES};

/// Headers the host writes itself. A plugin naming one would contradict the
/// framing the host is about to send, or point the request somewhere the
/// grant did not.
const RESERVED: [&str; 7] = [
    "host",
    "content-length",
    "transfer-encoding",
    "connection",
    "upgrade",
    "te",
    "trailer",
];

const METHODS: [&str; 6] = ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE"];

/// How much of the file is read and written at once.
const SEND_CHUNK: usize = 64 * 1024;

/// What is sent after the head.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequestBody {
    Empty,
    Bytes(Vec<u8>),
    /// A file read from disk as it is sent, so a large one is never held in
    /// memory. The caller has already decided the plugin may read it.
    File(PathBuf),
    /// Pieces sent one after another: a form upload's text, its file, and
    /// its closing text, with the file still read from disk as it goes.
    Parts(Vec<BodyPart>),
}

/// One piece of a [`RequestBody::Parts`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BodyPart {
    Bytes(Vec<u8>),
    File(PathBuf),
}

/// A piece ready to send: bytes in hand, or a file opened and measured.
enum Ready<'a> {
    Bytes(&'a [u8]),
    File(tokio::fs::File, u64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: RequestBody,
}

#[derive(Debug, Clone)]
pub struct RequestPolicy {
    /// How long the far end may go without accepting or sending a byte.
    pub idle: Duration,
    pub max_reply_bytes: usize,
    /// False: a plugin's request goes where its granted hosts resolve to, and
    /// the machines on the user's own network are not among them.
    pub allow_local_addresses: bool,
}

impl Default for RequestPolicy {
    fn default() -> Self {
        Self {
            idle: Duration::from_secs(60),
            max_reply_bytes: 256 * 1024,
            allow_local_addresses: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    /// As the server sent them, names lowercased.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// Why a request was refused before anything was sent.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RequestRefused {
    #[error("{0} is not a method ircx sends")]
    Method(String),
    #[error("{0} is set by ircx itself and cannot be sent by a plugin")]
    Reserved(String),
    #[error("{0:?} is not a header name")]
    HeaderName(String),
}

/// Checks the method and headers before a socket is opened. Separate from
/// [`send`] so the plugin hears about a malformed request while it is still
/// running, rather than in a callback after it has stopped.
pub fn check(request: &Request) -> Result<(), RequestRefused> {
    if !METHODS.contains(&request.method.as_str()) {
        return Err(RequestRefused::Method(request.method.clone()));
    }
    for (name, _) in &request.headers {
        let token = !name.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b));
        if !token {
            return Err(RequestRefused::HeaderName(name.clone()));
        }
        if RESERVED.contains(&name.to_ascii_lowercase().as_str()) {
            return Err(RequestRefused::Reserved(name.clone()));
        }
    }
    Ok(())
}

/// Sends `request` and returns the answer, calling `progress` with the bytes
/// of the body sent so far and the total as each piece goes out.
///
/// Cancelling is dropping the future: the socket closes with it, and nothing
/// half-sent is retried.
pub async fn send(
    request: &Request,
    policy: &RequestPolicy,
    mut progress: impl FnMut(u64, u64) + Send,
) -> Result<Response, HttpError> {
    let target = Target::parse(&request.url)?;
    check(request).map_err(|refused| HttpError::Refused {
        url: target.url(),
        why: refused.to_string(),
    })?;
    let host = target.host.clone();
    let idle = |what| HttpError::Timeout {
        host: host.clone(),
        timeout: what,
    };
    let io = |source| HttpError::Connect {
        host: target.host.clone(),
        source,
    };

    // Every file is opened and measured before anything is sent, so the
    // head can promise the length and a missing file fails before connecting.
    let mut pieces = Vec::new();
    let open = |path: &PathBuf| {
        let path = path.clone();
        async move {
            let opened = tokio::fs::File::open(&path).await?;
            let length = opened.metadata().await?.len();
            Ok::<_, std::io::Error>((opened, length))
        }
    };
    match &request.body {
        RequestBody::Empty => {}
        RequestBody::Bytes(bytes) => pieces.push(Ready::Bytes(bytes)),
        RequestBody::File(path) => {
            let (file, length) = open(path).await.map_err(io)?;
            pieces.push(Ready::File(file, length));
        }
        RequestBody::Parts(parts) => {
            for part in parts {
                match part {
                    BodyPart::Bytes(bytes) => pieces.push(Ready::Bytes(bytes)),
                    BodyPart::File(path) => {
                        let (file, length) = open(path).await.map_err(io)?;
                        pieces.push(Ready::File(file, length));
                    }
                }
            }
        }
    }
    let total: u64 = pieces
        .iter()
        .map(|piece| match piece {
            Ready::Bytes(bytes) => bytes.len() as u64,
            Ready::File(_, length) => *length,
        })
        .sum();

    let mut stream = timeout(policy.idle, connect(&target, policy.allow_local_addresses))
        .await
        .map_err(|_| idle(policy.idle))??;

    let head = head(&target, request, total);
    timeout(policy.idle, stream.write_all(&head))
        .await
        .map_err(|_| idle(policy.idle))?
        .map_err(io)?;

    progress(0, total);
    let mut sent = 0u64;
    let mut piece_buffer = vec![0u8; SEND_CHUNK];
    for piece in &mut pieces {
        match piece {
            Ready::Bytes(bytes) => {
                for chunk in bytes.chunks(SEND_CHUNK) {
                    timeout(policy.idle, stream.write_all(chunk))
                        .await
                        .map_err(|_| idle(policy.idle))?
                        .map_err(io)?;
                    sent += chunk.len() as u64;
                    progress(sent, total);
                }
            }
            Ready::File(file, length) => {
                // Exactly the length measured, even if the file grew while it
                // was being sent: more would be read as the next request.
                let mut left = *length;
                while left > 0 {
                    let want = SEND_CHUNK.min(usize::try_from(left).unwrap_or(SEND_CHUNK));
                    let read = file.read(&mut piece_buffer[..want]).await.map_err(io)?;
                    if read == 0 {
                        // It shrank. The server is waiting for bytes that
                        // will never come, so say what happened rather than
                        // time out.
                        return Err(HttpError::Connect {
                            host: target.host.clone(),
                            source: std::io::Error::new(
                                std::io::ErrorKind::UnexpectedEof,
                                "the file got shorter while it was being sent",
                            ),
                        });
                    }
                    timeout(policy.idle, stream.write_all(&piece_buffer[..read]))
                        .await
                        .map_err(|_| idle(policy.idle))?
                        .map_err(io)?;
                    left -= read as u64;
                    sent += read as u64;
                    progress(sent, total);
                }
            }
        }
    }
    timeout(policy.idle, stream.flush())
        .await
        .map_err(|_| idle(policy.idle))?
        .map_err(io)?;

    let mut buffer = Vec::new();
    let (status, headers, consumed) = loop {
        if let Some(parsed) = parse(&buffer, &target)? {
            break parsed;
        }
        let more = timeout(policy.idle, fill(&mut stream, &mut buffer))
            .await
            .map_err(|_| idle(policy.idle))?
            .map_err(io)?;
        if buffer.len() > MAX_HEAD_BYTES || !more {
            return Err(HttpError::Malformed {
                host: target.host.clone(),
            });
        }
    };
    buffer.drain(..consumed);

    let header = |name: &str| {
        headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    };
    let chunked = header("transfer-encoding")
        .is_some_and(|value| value.to_ascii_lowercase().contains("chunked"));
    let length: Option<usize> =
        header("content-length").and_then(|value| value.trim().parse().ok());

    let body = if request.method == "HEAD" || status == 204 || status == 304 {
        Vec::new()
    } else if chunked {
        timeout(
            policy.idle,
            read_chunked(&mut stream, buffer, &target, policy.max_reply_bytes),
        )
        .await
        .map_err(|_| idle(policy.idle))??
    } else {
        if length.is_some_and(|length| length > policy.max_reply_bytes) {
            return Err(HttpError::TooLarge {
                url: target.url(),
                max: policy.max_reply_bytes,
            });
        }
        loop {
            if length.is_some_and(|length| buffer.len() >= length) {
                buffer.truncate(length.unwrap_or(buffer.len()));
                break;
            }
            if buffer.len() > policy.max_reply_bytes {
                return Err(HttpError::TooLarge {
                    url: target.url(),
                    max: policy.max_reply_bytes,
                });
            }
            let more = timeout(policy.idle, fill(&mut stream, &mut buffer))
                .await
                .map_err(|_| idle(policy.idle))?
                .map_err(io)?;
            if !more {
                break;
            }
        }
        buffer
    };

    Ok(Response {
        status,
        headers,
        body,
    })
}

fn head(target: &Target, request: &Request, length: u64) -> Vec<u8> {
    let mut head = format!(
        "{} {} HTTP/1.1\r\n\
         Host: {}\r\n\
         User-Agent: ircx/{}\r\n\
         Accept-Encoding: identity\r\n\
         Connection: close\r\n",
        request.method,
        target.path,
        target.host_header(),
        env!("CARGO_PKG_VERSION"),
    );
    if request.body != RequestBody::Empty
        || matches!(request.method.as_str(), "POST" | "PUT" | "PATCH")
    {
        head.push_str(&format!("Content-Length: {length}\r\n"));
    }
    for (name, value) in &request.headers {
        head.push_str(&format!("{name}: {}\r\n", single_line(value)));
    }
    head.push_str("\r\n");
    head.into_bytes()
}

type Parsed = (u16, Vec<(String, String)>, usize);

fn parse(buffer: &[u8], target: &Target) -> Result<Option<Parsed>, HttpError> {
    let mut slots = [httparse::EMPTY_HEADER; super::MAX_HEADERS];
    let mut response = httparse::Response::new(&mut slots);
    match response.parse(buffer) {
        Ok(httparse::Status::Complete(consumed)) => {
            let status = response.code.ok_or_else(|| HttpError::Malformed {
                host: target.host.clone(),
            })?;
            let headers = response
                .headers
                .iter()
                .map(|header| {
                    (
                        header.name.to_ascii_lowercase(),
                        String::from_utf8_lossy(header.value).into_owned(),
                    )
                })
                .collect();
            Ok(Some((status, headers, consumed)))
        }
        Ok(httparse::Status::Partial) => Ok(None),
        Err(_) => Err(HttpError::Malformed {
            host: target.host.clone(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(method: &str, headers: &[(&str, &str)]) -> Request {
        Request {
            method: method.into(),
            url: "https://example.com/x".into(),
            headers: headers
                .iter()
                .map(|(name, value)| ((*name).into(), (*value).into()))
                .collect(),
            body: RequestBody::Empty,
        }
    }

    #[test]
    fn only_ordinary_methods_are_sent() {
        assert!(check(&request("PUT", &[])).is_ok());
        assert_eq!(
            check(&request("CONNECT", &[])),
            Err(RequestRefused::Method("CONNECT".into()))
        );
        assert!(
            check(&request("put", &[])).is_err(),
            "methods are case-sensitive"
        );
    }

    #[test]
    fn the_framing_headers_are_the_hosts() {
        for name in ["Host", "content-length", "Transfer-Encoding", "Connection"] {
            assert_eq!(
                check(&request("POST", &[(name, "x")])),
                Err(RequestRefused::Reserved(name.into())),
                "{name}"
            );
        }
        assert!(check(&request("POST", &[("Authorization", "Bearer x")])).is_ok());
    }

    #[test]
    fn a_header_name_cannot_smuggle_a_line() {
        assert!(matches!(
            check(&request("GET", &[("X-A\r\nHost", "evil")])),
            Err(RequestRefused::HeaderName(_))
        ));
        assert!(matches!(
            check(&request("GET", &[("", "x")])),
            Err(RequestRefused::HeaderName(_))
        ));
    }

    #[test]
    fn a_header_value_loses_its_line_breaks() {
        let target = Target::parse("https://example.com/x").expect("a target");
        let head = head(
            &target,
            &request("GET", &[("X-Note", "a\r\nHost: evil")]),
            0,
        );
        let text = String::from_utf8(head).expect("text");
        assert!(text.contains("X-Note: aHost: evil\r\n"), "{text}");
        assert_eq!(text.matches("\r\nHost:").count(), 1, "{text}");
    }

    #[test]
    fn a_body_is_framed_by_its_length() {
        let target = Target::parse("https://example.com/up").expect("a target");
        let mut put = request("PUT", &[]);
        put.body = RequestBody::Bytes(vec![0; 5]);
        let text = String::from_utf8(head(&target, &put, 5)).expect("text");
        assert!(text.starts_with("PUT /up HTTP/1.1\r\n"), "{text}");
        assert!(text.contains("Content-Length: 5\r\n"), "{text}");
        let get = String::from_utf8(head(&target, &request("GET", &[]), 0)).expect("text");
        assert!(!get.contains("Content-Length"), "{get}");
    }
}
