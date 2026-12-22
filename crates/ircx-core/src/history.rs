//! The `draft/chathistory` request: what to ask a server for, given what the
//! archive already holds.

use ircx_proto::MessageBuilder;
use time::{OffsetDateTime, UtcOffset};

use crate::session::build;

/// How much to ask for when the server states no limit of its own.
pub(crate) const PAGE: u32 = 200;

/// How many conversations one `TARGETS` answer may name.
pub(crate) const TARGETS: u32 = 50;

/// How many pages of one gap to fetch before giving up on catching all of it.
pub(crate) const GAP_PAGES: u32 = 10;

/// How much of that budget is spent walking forward from the archive's
/// watermark before the walk turns round and spends the rest at the near end.
pub(crate) const GAP_FORWARD: u32 = GAP_PAGES / 2;

/// Which conversations were spoken in between `since` and now.
pub(crate) fn targets(since: &str, now: &str) -> Option<String> {
    let from = at(since)?;
    let to = at(now)?;
    build(
        "CHATHISTORY",
        &["TARGETS", &from, &to, &TARGETS.to_string()],
    )
}

/// Where the ask for a gap starts from.
pub(crate) struct Resume<'a> {
    pub(crate) timestamp: &'a str,
    /// `None` on the first request of a gap, which has only the archive's
    /// watermark to go on, and from any server that sends no `msgid`.
    pub(crate) msgid: Option<&'a str>,
}

/// `since` is where this conversation was last heard from.
pub(crate) fn request(target: &str, since: Option<Resume<'_>>, limit: u32) -> Option<String> {
    let limit = limit.to_string();
    match since.and_then(selector) {
        Some(after) => build("CHATHISTORY", &["AFTER", target, &after, &limit]),
        None => build("CHATHISTORY", &["LATEST", target, "*", &limit]),
    }
}

/// The page behind what a reader already holds, which is the other direction
/// from `request`.
pub(crate) fn before(
    target: &str,
    from: Resume<'_>,
    limit: u32,
    label: Option<&str>,
) -> Option<String> {
    let selector = selector(from)?;
    let mut request = MessageBuilder::new("CHATHISTORY");
    if let Some(label) = label {
        request = request.tag("label", Some(label.to_string()));
    }
    request
        .param("BEFORE")
        .param(target)
        .param(selector)
        .param(limit.to_string())
        .build()
        .ok()
        .map(|message| message.to_line())
}

/// A millisecond before the message named, which is where a row belonging above
/// it goes.
pub(crate) fn just_before(timestamp: &str) -> Option<String> {
    let at = OffsetDateTime::parse(timestamp, &time::format_description::well_known::Rfc3339)
        .ok()?
        - time::Duration::milliseconds(1);
    at.format(&time::format_description::well_known::Rfc3339)
        .ok()
}

/// The msgid where there is one to use, and the timestamp otherwise.
fn selector(from: Resume<'_>) -> Option<String> {
    from.msgid
        .filter(|id| !id.is_empty() && !id.contains([' ', '\r', '\n', '\0']))
        .map(|id| format!("msgid={id}"))
        .or_else(|| at(from.timestamp))
}

/// `timestamp=` is milliseconds and a `Z`.
fn at(timestamp: &str) -> Option<String> {
    let at = OffsetDateTime::parse(timestamp, &time::format_description::well_known::Rfc3339)
        .ok()?
        .to_offset(UtcOffset::UTC);
    Some(format!(
        "timestamp={:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        at.year(),
        u8::from(at.month()),
        at.day(),
        at.hour(),
        at.minute(),
        at.second(),
        at.millisecond(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at_only(timestamp: &str) -> Resume<'_> {
        Resume {
            timestamp,
            msgid: None,
        }
    }

    #[test]
    fn an_empty_archive_asks_for_the_most_recent_page() {
        assert_eq!(
            request("#ircx", None, 200).as_deref(),
            Some("CHATHISTORY LATEST #ircx * 200")
        );
    }

    #[test]
    fn a_reader_scrolling_back_asks_for_the_page_behind_what_they_hold() {
        assert_eq!(
            before(
                "#ircx",
                at_only("2026-07-31T09:15:04.123456789Z"),
                200,
                Some("ircx-1")
            )
            .as_deref(),
            Some("@label=ircx-1 CHATHISTORY BEFORE #ircx timestamp=2026-07-31T09:15:04.123Z 200")
        );
    }

    #[test]
    fn a_page_back_prefers_the_msgid_the_server_gave() {
        let from = Resume {
            timestamp: "2026-07-31T09:15:04.123Z",
            msgid: Some("pqpmmxnsetcinv4abh5jmxn3gs"),
        };

        assert_eq!(
            before("#ircx", from, 200, Some("ircx-7")).as_deref(),
            Some("@label=ircx-7 CHATHISTORY BEFORE #ircx msgid=pqpmmxnsetcinv4abh5jmxn3gs 200")
        );
    }

    /// The second half of a gap fill asks the same question with nobody waiting
    /// on the answer, so it goes out bare.
    #[test]
    fn a_gap_walking_back_asks_without_a_label() {
        assert_eq!(
            before("#ircx", at_only("2026-07-31T09:15:04.123Z"), 200, None).as_deref(),
            Some("CHATHISTORY BEFORE #ircx timestamp=2026-07-31T09:15:04.123Z 200")
        );
    }

    /// Where `request` falls back to the latest page, this asks for nothing.
    #[test]
    fn a_page_back_from_a_timestamp_that_will_not_parse_asks_for_nothing() {
        assert!(before("#ircx", at_only("the other day"), 200, Some("ircx-1")).is_none());
        assert_eq!(
            request("#ircx", Some(at_only("the other day")), 200).as_deref(),
            Some("CHATHISTORY LATEST #ircx * 200")
        );
    }

    #[test]
    fn an_archive_asks_for_what_came_after_it() {
        assert_eq!(
            request("#ircx", Some(at_only("2026-07-31T09:15:04.123456789Z")), 50).as_deref(),
            Some("CHATHISTORY AFTER #ircx timestamp=2026-07-31T09:15:04.123Z 50")
        );
    }

    #[test]
    fn a_timestamp_off_utc_is_asked_for_in_utc() {
        assert_eq!(
            request("#ircx", Some(at_only("2026-07-31T11:15:04+02:00")), 50).as_deref(),
            Some("CHATHISTORY AFTER #ircx timestamp=2026-07-31T09:15:04.000Z 50")
        );
    }

    #[test]
    fn a_timestamp_that_will_not_parse_asks_for_the_latest_page() {
        assert_eq!(
            request("#ircx", Some(at_only("whenever")), 200).as_deref(),
            Some("CHATHISTORY LATEST #ircx * 200")
        );
    }

    #[test]
    fn a_msgid_is_asked_for_ahead_of_the_timestamp_beside_it() {
        let resume = Resume {
            timestamp: "2026-07-31T09:15:04.123Z",
            msgid: Some("pqpmmxnsetcinv4abh5jmxn3gs"),
        };
        assert_eq!(
            request("#ircx", Some(resume), 200).as_deref(),
            Some("CHATHISTORY AFTER #ircx msgid=pqpmmxnsetcinv4abh5jmxn3gs 200")
        );
    }

    /// Unescaping a tag value turns `\s` into a space, so a msgid can arrive
    /// holding one.
    #[test]
    fn a_msgid_that_would_not_survive_the_line_falls_back_to_the_timestamp() {
        for id in ["", "two words", "line\r\nbreak"] {
            let resume = Resume {
                timestamp: "2026-07-31T09:15:04.123Z",
                msgid: Some(id),
            };
            assert_eq!(
                request("#ircx", Some(resume), 200).as_deref(),
                Some("CHATHISTORY AFTER #ircx timestamp=2026-07-31T09:15:04.123Z 200"),
                "{id:?} should have been passed over"
            );
        }
    }
}
