//! The glue to ircx: settings in, requests out, and a queue between calls.

// The generated bindings pass a whole record as separate arguments.
#![allow(clippy::too_many_arguments)]

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::provider::{self, Body, Planned, Provider, Shape};

wit_bindgen::generate!({ path: "../../crates/ircx-plugin/wit", world: "plugin-with-actions" });

use ircx::plugin::host;
use ircx::plugin::types::{BodyPart, HttpBody, HttpRequest};

/// A file waiting its turn.
struct Queued {
    handle: u32,
    name: String,
}

/// What a running request is for.
enum Stage {
    /// Sending `name` to `url`.
    Upload { name: String, url: String },
    /// Asking whether `link` opens for anyone else.
    Check { name: String, link: String },
}

/// One press of the button, between its requests.
struct Job {
    target: String,
    stage: Stage,
    rest: VecDeque<Queued>,
}

thread_local! {
    /// Jobs by the id of their running request. Held in the instance, which
    /// ircx keeps between calls; one started again (its settings changed)
    /// starts empty, and a request that finishes after that says so.
    static JOBS: RefCell<HashMap<u64, Job>> = RefCell::new(HashMap::new());
}

struct Uploads;

impl Guest for Uploads {
    fn on_action(pressed: ActionRequest) -> Result<Option<String>, String> {
        if pressed.action != "upload" {
            return Err(format!("Uploads has no action called {}", pressed.action));
        }
        let provider = read_provider()?;
        let mut said = Vec::new();
        let mut queue = VecDeque::new();
        for file in pressed.files {
            match provider::too_large(&file.name, file.size, provider.largest) {
                Some(refused) => said.push(refused),
                None => queue.push_back(Queued {
                    handle: file.handle,
                    name: file.name,
                }),
            }
        }
        said.extend(next(&provider, pressed.target, queue));
        Ok(joined(said))
    }

    fn on_http_done(
        id: u64,
        outcome: Result<HttpResponse, String>,
    ) -> Result<Option<String>, String> {
        let Some(job) = JOBS.with_borrow_mut(|jobs| jobs.remove(&id)) else {
            return Ok(Some(
                "An upload finished after Uploads was restarted, so ircx no longer knows where \
                 its link was going. Upload the file again."
                    .into(),
            ));
        };
        let Job {
            target,
            stage,
            mut rest,
        } = job;
        let mut said = Vec::new();
        match stage {
            Stage::Upload { name, url } => {
                let host = provider::host_of(&url).unwrap_or_else(|| url.clone());
                match outcome {
                    Err(why) if why == "cancelled" => {
                        let left = rest.len();
                        rest.clear();
                        said.push(match left {
                            0 => format!("The upload of {name} was cancelled."),
                            n => format!(
                                "The upload of {name} was cancelled, and the {n} after it were \
                                 not sent."
                            ),
                        });
                    }
                    Err(why) => said.push(format!("{name} was not uploaded: {why}")),
                    Ok(response) => {
                        let location = response
                            .headers
                            .iter()
                            .find(|(header, _)| header == "location")
                            .map(|(_, value)| value.as_str());
                        match provider::refusal(&name, &host, response.status, location) {
                            Some(refused) => said.push(refused),
                            None => {
                                let reply = String::from_utf8_lossy(&response.body);
                                let link =
                                    provider::link_from(response.status, location, &reply, &url);
                                // Only a link on the server it was sent to can be
                                // asked about: any other host was never granted.
                                if provider::host_of(&link).as_deref() == Some(host.as_str()) {
                                    match check(&name, &link) {
                                        Ok(check_id) => {
                                            JOBS.with_borrow_mut(|jobs| {
                                                jobs.insert(
                                                    check_id,
                                                    Job {
                                                        target,
                                                        stage: Stage::Check { name, link },
                                                        rest,
                                                    },
                                                )
                                            });
                                            return Ok(None);
                                        }
                                        Err(_) => said.extend(deliver(&target, &name, &link)),
                                    }
                                } else {
                                    said.extend(deliver(&target, &name, &link));
                                }
                            }
                        }
                    }
                }
            }
            Stage::Check { name, link } => {
                // A server that will not answer a HEAD says nothing either
                // way, and silence is not a reason to hold a link back.
                let held = outcome
                    .ok()
                    .and_then(|response| provider::unreadable(response.status));
                match held {
                    Some(why) => said.push(format!("{why}\n{link}")),
                    None => said.extend(deliver(&target, &name, &link)),
                }
            }
        }
        if !rest.is_empty() {
            match read_provider() {
                Ok(provider) => said.extend(next(&provider, target, rest)),
                Err(why) => said.push(why),
            }
        }
        Ok(joined(said))
    }

    fn run_command(_request: CommandRequest) -> Result<Option<String>, String> {
        Err("Uploads has no commands".into())
    }

    fn annotate(_batch: Batch) -> Result<Vec<Note>, String> {
        Ok(Vec::new())
    }

    fn notify(_batch: Batch) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }
}

/// Starts the first file in `queue` that can be started, and keeps the rest
/// for when it finishes. Returns what to tell the user.
fn next(provider: &Provider, target: String, mut queue: VecDeque<Queued>) -> Vec<String> {
    let mut said = Vec::new();
    while let Some(file) = queue.pop_front() {
        match start(provider, &file) {
            Ok((id, url)) => {
                JOBS.with_borrow_mut(|jobs| {
                    jobs.insert(
                        id,
                        Job {
                            target,
                            stage: Stage::Upload {
                                name: file.name,
                                url,
                            },
                            rest: queue,
                        },
                    )
                });
                return said;
            }
            Err(why) => said.push(why),
        }
    }
    said
}

/// Starts one upload and returns its request's id and the address it went
/// to.
fn start(provider: &Provider, file: &Queued) -> Result<(u64, String), String> {
    let secret = match provider.shape {
        Shape::S3 => host::config_get("secret-key")?,
        _ => host::config_get("token")?,
    };
    let mut random = [0u8; provider::PREFIX_BYTES];
    let mut boundary = [0u8; provider::BOUNDARY_BYTES];
    getrandom::fill(&mut random)
        .and_then(|()| getrandom::fill(&mut boundary))
        .map_err(|_| "This computer would not give Uploads random bytes to name the file with")?;
    let unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_secs())
        .unwrap_or_default();
    let Planned {
        method,
        url,
        headers,
        body,
    } = provider::plan(
        provider,
        secret.as_deref(),
        &file.name,
        &random,
        &boundary,
        unix,
    )?;
    let request = HttpRequest {
        method: method.into(),
        url: url.clone(),
        headers,
        body: HttpBody::None,
        label: format!("Uploading {}", file.name),
    };
    let id = match body {
        Body::File => host::start_request(&HttpRequest {
            body: HttpBody::File(file.handle),
            ..request
        }),
        Body::Around { before, after } => host::start_request_parts(
            &request,
            &[
                BodyPart::Bytes(before),
                BodyPart::File(file.handle),
                BodyPart::Bytes(after),
            ],
        ),
    }
    .map_err(|why| format!("{} was not uploaded: {why}", file.name))?;
    Ok((id, url))
}

/// Asks whether a link opens, without fetching the file.
fn check(name: &str, link: &str) -> Result<u64, String> {
    host::start_request(&HttpRequest {
        method: "HEAD".into(),
        url: link.into(),
        headers: Vec::new(),
        body: HttpBody::None,
        label: format!("Checking the link to {name}"),
    })
}

/// Sends the link to the conversation, or says why it could not.
fn deliver(target: &str, name: &str, link: &str) -> Option<String> {
    host::send(target, link)
        .err()
        .map(|why| format!("{name} was uploaded to {link}, but the link was not sent: {why}"))
}

/// The settings, read at the moment of the press so a change takes effect on
/// the next file.
fn read_provider() -> Result<Provider, String> {
    let text =
        |key: &str| -> Result<String, String> { Ok(host::config_get(key)?.unwrap_or_default()) };
    let shape = Shape::parse(&text("shape")?).unwrap_or(Shape::Form);
    let largest_mb: f64 = text("largest")?.parse().unwrap_or(25.0);
    let header = text("header")?;
    Ok(Provider {
        shape,
        endpoint: text("endpoint")?,
        file_field: text("file-field")?,
        fields: provider::parse_fields(&text("fields")?),
        header: (!header.trim().is_empty()).then(|| header.trim().to_owned()),
        access_key_id: text("access-key-id")?,
        region: text("region")?,
        largest: (largest_mb.max(1.0) * 1024.0 * 1024.0) as u64,
    })
}

fn joined(said: Vec<String>) -> Option<String> {
    (!said.is_empty()).then(|| said.join("\n"))
}

export!(Uploads);
