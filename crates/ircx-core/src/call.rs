//! The call signalling's wire format and nothing else: what goes in the call
//! tag of a `TAGMSG` and how it reads back.
//!
//! IRC carries only enough to open a connection. A value is an operation, the
//! call's id and whatever that operation needs, separated by spaces, which the
//! tag escaping carries as `\s`. A handshake is the packed SDP `ircx-media`
//! writes, then the sender's identity key and its signature, joined by dots;
//! `identity` seals and opens them, and this side only checks they fit.

/// The client tag every call line carries.
pub const TAG: &str = "+sykk.github.io/call";

/// Names the channel whose voice room a `meet` or `full` is about.
pub const CONTEXT_TAG: &str = "+draft/channel-context";

/// The metadata key on a nick naming the channel whose voice room it is in.
pub const ROOM_KEY: &str = "sykk.github.io/call";

/// The metadata key on a channel an op gave a voice room.
pub const VOICE_KEY: &str = "sykk.github.io/voice";

/// Token requests to a room bot and its answers.
pub const ROOM_TAG: &str = "+sykk.github.io/room";

/// A LiveKit room's key, asked for and passed on.
pub const ROOMKEY_TAG: &str = "+sykk.github.io/roomkey";

/// The room bot's nick when a channel's voice key names none.
pub const DEFAULT_BOT: &str = "rooms";

/// The protocol a `ring` speaks. A ring naming another is not answered, which
/// the caller sees as nobody answering. Version 2 signs every handshake.
pub const VERSION: u32 = 2;

/// The most a handshake may hold. Client tags get 4094 bytes in all, and the
/// rest of the line has to fit beside it.
pub const HANDSHAKE_LIMIT: usize = 3000;

/// The longest call id.
const ID_LIMIT: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signal {
    /// The caller wants to talk. It carries no address.
    Ring {
        id: String,
        version: u32,
        video: bool,
    },
    /// The callee's client is showing the call to its person.
    Ringing {
        id: String,
    },
    /// The callee answered, with its handshake.
    Accept {
        id: String,
        handshake: String,
    },
    Decline {
        id: String,
    },
    /// The caller's handshake, sent once the callee has answered.
    Connect {
        id: String,
        handshake: String,
    },
    Hangup {
        id: String,
    },
    /// Someone joining a voice room, with their offer, to one person in it.
    Meet {
        id: String,
        handshake: String,
    },
    /// The voice room already holds as many as it can.
    Full {
        id: String,
    },
}

impl Signal {
    pub fn id(&self) -> &str {
        match self {
            Signal::Ring { id, .. }
            | Signal::Ringing { id }
            | Signal::Accept { id, .. }
            | Signal::Decline { id }
            | Signal::Connect { id, .. }
            | Signal::Hangup { id }
            | Signal::Meet { id, .. }
            | Signal::Full { id } => id,
        }
    }

    /// The tag's value, before tag escaping.
    pub fn to_value(&self) -> String {
        match self {
            Signal::Ring { id, version, video } => {
                let media = if *video { "video" } else { "audio" };
                format!("ring {id} {version} {media}")
            }
            Signal::Ringing { id } => format!("ringing {id}"),
            Signal::Accept { id, handshake } => format!("accept {id} {handshake}"),
            Signal::Decline { id } => format!("decline {id}"),
            Signal::Connect { id, handshake } => format!("connect {id} {handshake}"),
            Signal::Hangup { id } => format!("hangup {id}"),
            Signal::Meet { id, handshake } => format!("meet {id} {handshake}"),
            Signal::Full { id } => format!("full {id}"),
        }
    }
}

/// `None` for anything this version cannot read, which is then dropped.
pub fn parse(value: &str) -> Option<Signal> {
    let mut words = value.split(' ');
    let op = words.next()?;
    let id = words.next().filter(|id| is_id(id))?.to_string();
    let signal = match op {
        "ring" => {
            let version = words.next()?.parse().ok()?;
            let video = match words.next()? {
                "audio" => false,
                "video" => true,
                _ => return None,
            };
            Signal::Ring { id, version, video }
        }
        "ringing" => Signal::Ringing { id },
        "accept" => Signal::Accept {
            id,
            handshake: handshake(words.next()?)?,
        },
        "decline" => Signal::Decline { id },
        "connect" => Signal::Connect {
            id,
            handshake: handshake(words.next()?)?,
        },
        "hangup" => Signal::Hangup { id },
        "meet" => Signal::Meet {
            id,
            handshake: handshake(words.next()?)?,
        },
        "full" => Signal::Full { id },
        _ => return None,
    };
    // Anything after what the operation takes is a value from a version this
    // one does not know, and guessing at it is worse than dropping it.
    match words.next() {
        Some(_) => None,
        None => Some(signal),
    }
}

/// Whether `handshake` can travel: base64 of either alphabet in dotted parts,
/// and short enough.
pub fn is_handshake(handshake: &str) -> bool {
    !handshake.is_empty()
        && handshake.len() <= HANDSHAKE_LIMIT
        && handshake.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'-' | b'_' | b'.')
        })
}

/// The packed SDP at the front of a sealed handshake.
pub fn packed(handshake: &str) -> &str {
    handshake.split('.').next().unwrap_or(handshake)
}

fn handshake(word: &str) -> Option<String> {
    is_handshake(word).then(|| word.to_string())
}

fn is_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= ID_LIMIT
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(signal: Signal) {
        assert_eq!(parse(&signal.to_value()), Some(signal));
    }

    #[test]
    fn every_signal_reads_back_as_it_was_written() {
        let id = "8b1f0e6c4d2a4c1f9e3b7a5d6c8e0f12".to_string();
        let handshake = "eyJ1ZnJhZyI6ImFiY2QifQ==".to_string();
        round_trip(Signal::Ring {
            id: id.clone(),
            version: VERSION,
            video: false,
        });
        round_trip(Signal::Ring {
            id: id.clone(),
            version: VERSION,
            video: true,
        });
        round_trip(Signal::Ringing { id: id.clone() });
        round_trip(Signal::Accept {
            id: id.clone(),
            handshake: handshake.clone(),
        });
        round_trip(Signal::Decline { id: id.clone() });
        round_trip(Signal::Connect {
            id: id.clone(),
            handshake: handshake.clone(),
        });
        round_trip(Signal::Meet {
            id: id.clone(),
            handshake: handshake.clone(),
        });
        round_trip(Signal::Full { id: id.clone() });
        round_trip(Signal::Hangup { id });
    }

    #[test]
    fn a_ring_names_its_version_and_media() {
        assert_eq!(
            parse("ring abc 1 video"),
            Some(Signal::Ring {
                id: "abc".into(),
                version: 1,
                video: true
            })
        );
        // A later version still parses, so the session can decide not to
        // answer it rather than the parser hiding that it arrived.
        assert_eq!(
            parse("ring abc 2 audio"),
            Some(Signal::Ring {
                id: "abc".into(),
                version: 2,
                video: false
            })
        );
        assert_eq!(parse("ring abc 1 hologram"), None);
        assert_eq!(parse("ring abc one audio"), None);
        assert_eq!(parse("ring abc 1"), None);
    }

    #[test]
    fn drops_what_it_cannot_read() {
        assert_eq!(parse(""), None);
        assert_eq!(parse("ring"), None);
        assert_eq!(parse("wave abc"), None);
        assert_eq!(parse("hangup abc extra"), None);
        assert_eq!(parse("accept abc"), None);
        assert_eq!(parse("hangup a;b"), None);
        assert_eq!(parse(&format!("hangup {}", "a".repeat(65))), None);
        assert_eq!(parse("accept abc not base64!"), None);
        assert_eq!(parse("accept abc ab!cd"), None);
    }

    #[test]
    fn a_handshake_has_to_fit_in_a_tag() {
        assert!(is_handshake(&"A".repeat(HANDSHAKE_LIMIT)));
        assert!(!is_handshake(&"A".repeat(HANDSHAKE_LIMIT + 1)));
        assert!(!is_handshake(""));
        assert!(is_handshake("ab-_+/="));
        assert!(is_handshake("YWJj.a2V5.c2ln"));
        assert_eq!(packed("YWJj.a2V5.c2ln"), "YWJj");
        assert_eq!(packed("YWJj"), "YWJj");
    }
}
