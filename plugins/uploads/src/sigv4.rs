//! AWS Signature Version 4, enough of it to store one object.
//!
//! Not an SDK. It signs a single `PUT` for the one operation this plugin
//! performs against S3-compatible storage, and knows nothing about sessions,
//! chunked uploads or temporary credentials.
//!
//! The body is a file ircx streams from disk, which this plugin never holds,
//! so an upload is signed with `UNSIGNED-PAYLOAD`: the signature covers the
//! request line and headers, and TLS covers the bytes. S3, R2, MinIO and B2
//! all take it over https, and the endpoint setting only takes https.
//!
//! `signed()` is checked against the example AWS publishes for a single-chunk
//! `PUT`, which is the same operation with the payload hash given.

use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

/// What the provider issued. The secret is read at the moment of the upload
/// and never held anywhere it could be shown.
pub struct Credentials<'a> {
    pub access_key_id: &'a str,
    pub secret: &'a str,
    pub region: &'a str,
}

/// What an upload says in place of the body's hash.
pub const UNSIGNED_PAYLOAD: &str = "UNSIGNED-PAYLOAD";

/// The service name in the credential scope. Every S3-compatible provider uses
/// S3's, whatever they call themselves.
const SERVICE: &str = "s3";
const ALGORITHM: &str = "AWS4-HMAC-SHA256";

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn sha256_hex(body: &[u8]) -> String {
    hex(&Sha256::digest(body))
}

/// The headers to add to the request, in the order they should be sent.
///
/// `host` and `path` must be exactly what is sent — a signature covering a
/// different host or path is rejected with nothing to say why. `unix` is the
/// time in seconds since 1970, UTC.
///
/// `extra` is every other header that will be sent and should be covered.
/// Anything sent but not listed here is unsigned, which S3 allows for
/// everything except its own `x-amz-` headers.
pub fn signed(
    method: &str,
    host: &str,
    path: &str,
    payload_sha256: &str,
    extra: &[(String, String)],
    credentials: &Credentials,
    unix: u64,
) -> Vec<(String, String)> {
    let stamp = timestamp(unix);
    let day = &stamp[..8];

    // Everything that will be covered, lowercased and sorted, which is what the
    // canonical form is: the same request written one way whoever sends it.
    let mut headers: Vec<(String, String)> = extra
        .iter()
        .map(|(name, value)| (name.to_lowercase(), value.trim().to_owned()))
        .collect();
    headers.push(("host".into(), host.to_owned()));
    headers.push(("x-amz-content-sha256".into(), payload_sha256.to_owned()));
    headers.push(("x-amz-date".into(), stamp.clone()));
    headers.sort_by(|a, b| a.0.cmp(&b.0));

    let signed_headers = headers
        .iter()
        .map(|(name, _)| name.as_str())
        .collect::<Vec<_>>()
        .join(";");
    let canonical_headers: String = headers
        .iter()
        .map(|(name, value)| format!("{name}:{value}\n"))
        .collect();

    // A query string, when one is sent, is signed too.
    let (path, query) = match path.split_once('?') {
        Some((path, query)) => (path, query),
        None => (path, ""),
    };
    let canonical_request = format!(
        "{method}\n{path}\n{query}\n{canonical_headers}\n{signed_headers}\n{payload_sha256}"
    );

    let scope = format!("{day}/{}/{SERVICE}/aws4_request", credentials.region);
    let to_sign = format!(
        "{ALGORITHM}\n{stamp}\n{scope}\n{}",
        sha256_hex(canonical_request.as_bytes())
    );

    let signature = hex(&mac(&signing_key(credentials, day), to_sign.as_bytes()));
    let authorization = format!(
        "{ALGORITHM} Credential={}/{scope}, SignedHeaders={signed_headers}, Signature={signature}",
        credentials.access_key_id
    );

    vec![
        ("x-amz-content-sha256".into(), payload_sha256.to_owned()),
        ("x-amz-date".into(), stamp),
        ("Authorization".into(), authorization),
    ]
}

/// `YYYYMMDDTHHMMSSZ`, which is the only format the signature accepts.
fn timestamp(unix: u64) -> String {
    let days = unix / 86_400;
    let seconds = unix % 86_400;
    let (year, month, day) = civil(days);
    format!(
        "{year:04}{month:02}{day:02}T{:02}{:02}{:02}Z",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

/// The calendar date `days` after 1970-01-01, by Howard Hinnant's
/// `civil_from_days`. Written out rather than pulled in, because it is the
/// only date this plugin ever formats.
fn civil(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

fn mac(key: &[u8], data: &[u8]) -> Vec<u8> {
    // HMAC takes a key of any length, so this cannot fail.
    let mut mac = match Hmac::<Sha256>::new_from_slice(key) {
        Ok(mac) => mac,
        Err(_) => unreachable!("HMAC accepts any key length"),
    };
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

/// The key is the secret walked through date, region and service, so a stolen
/// signature is good for one day in one region for one service and nothing else.
fn signing_key(credentials: &Credentials, day: &str) -> Vec<u8> {
    let date = mac(
        format!("AWS4{}", credentials.secret).as_bytes(),
        day.as_bytes(),
    );
    let region = mac(&date, credentials.region.as_bytes());
    let service = mac(&region, SERVICE.as_bytes());
    mac(&service, b"aws4_request")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2013-05-24T00:00:00Z, the clock in Amazon's example.
    const MAY_24_2013: u64 = 1_369_353_600;

    /// Amazon's own worked example for storing an object in a single chunk,
    /// from "Signature Calculations for the Authorization Header". Their
    /// credentials, their bucket, their clock, their answer.
    ///
    /// Worth having as the whole of the conformance evidence: every part of
    /// this is a string transformation with no failure mode short of a wrong
    /// signature, and a wrong signature is a 403 with nothing in it to debug.
    fn aws_example() -> (String, Vec<(String, String)>) {
        let body = b"Welcome to Amazon S3.";
        let payload = sha256_hex(body);
        assert_eq!(
            payload, "44ce7dd67c959e0d3524ffac1771dfbba87d2b6b4b4e99e42034a8b803f8b072",
            "the example's own payload hash, so a failure below is the signature"
        );

        let extra = vec![
            (
                "Date".to_owned(),
                "Fri, 24 May 2013 00:00:00 GMT".to_owned(),
            ),
            (
                "x-amz-storage-class".to_owned(),
                "REDUCED_REDUNDANCY".to_owned(),
            ),
        ];

        let headers = signed(
            "PUT",
            "examplebucket.s3.amazonaws.com",
            "/test%24file.text",
            &payload,
            &extra,
            &Credentials {
                access_key_id: "AKIAIOSFODNN7EXAMPLE",
                secret: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
                region: "us-east-1",
            },
            MAY_24_2013,
        );
        (payload, headers)
    }

    fn header<'a>(headers: &'a [(String, String)], name: &str) -> &'a str {
        headers
            .iter()
            .find(|(held, _)| held == name)
            .map(|(_, value)| value.as_str())
            .unwrap_or_else(|| panic!("no {name} header"))
    }

    #[test]
    fn matches_the_signature_aws_publishes() {
        let (_, headers) = aws_example();

        assert_eq!(
            header(&headers, "Authorization"),
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request, \
             SignedHeaders=date;host;x-amz-content-sha256;x-amz-date;x-amz-storage-class, \
             Signature=98ad721746da40c64f1a55b78f14c238d841ea1380cd77a1b5971af0ece108bd"
        );
    }

    #[test]
    fn sends_the_date_and_the_payload_hash_it_signed() {
        let (payload, headers) = aws_example();

        assert_eq!(header(&headers, "x-amz-date"), "20130524T000000Z");
        assert_eq!(header(&headers, "x-amz-content-sha256"), payload);
    }

    /// The date is worked out by hand, so check it where calendars go wrong:
    /// a leap day, the turn of a century that is a leap year, and the end of
    /// a day.
    #[test]
    fn the_timestamp_is_the_calendar_date() {
        assert_eq!(timestamp(0), "19700101T000000Z");
        assert_eq!(timestamp(951_782_400), "20000229T000000Z");
        assert_eq!(timestamp(1_709_251_199), "20240229T235959Z");
        assert_eq!(timestamp(4_102_444_800), "21000101T000000Z");
    }

    /// An upload is signed without its body's hash, and says so in the
    /// header S3 reads, so the two cannot disagree.
    #[test]
    fn an_unsigned_payload_is_sent_as_it_was_signed() {
        let headers = signed(
            "PUT",
            "bucket.example.com",
            "/object",
            UNSIGNED_PAYLOAD,
            &[],
            &Credentials {
                access_key_id: "key",
                secret: "secret",
                region: "us-east-1",
            },
            MAY_24_2013,
        );
        assert_eq!(header(&headers, "x-amz-content-sha256"), "UNSIGNED-PAYLOAD");
    }

    /// Every part of the key is walked in, so a signature is good for one day,
    /// one region and one service. Changing any of them changes the answer.
    #[test]
    fn a_signature_is_bound_to_its_day_and_region() {
        let payload = sha256_hex(b"");
        let sign_at = |region: &str, unix: u64| {
            let headers = signed(
                "PUT",
                "bucket.example.com",
                "/object",
                &payload,
                &[],
                &Credentials {
                    access_key_id: "key",
                    secret: "secret",
                    region,
                },
                unix,
            );
            header(&headers, "Authorization").to_owned()
        };

        let first = sign_at("us-east-1", MAY_24_2013);
        assert_ne!(first, sign_at("eu-west-1", MAY_24_2013), "region is in it");
        assert_ne!(first, sign_at("us-east-1", 1_369_440_000), "so is the day");
    }

    /// A provider on a port signs the host it is sent, port and all.
    #[test]
    fn the_host_it_signs_is_the_host_it_is_given() {
        let payload = sha256_hex(b"");
        let creds = Credentials {
            access_key_id: "key",
            secret: "secret",
            region: "us-east-1",
        };

        let plain = signed(
            "PUT",
            "s3.example.com",
            "/o",
            &payload,
            &[],
            &creds,
            MAY_24_2013,
        );
        let ported = signed(
            "PUT",
            "s3.example.com:9000",
            "/o",
            &payload,
            &[],
            &creds,
            MAY_24_2013,
        );

        assert_ne!(
            header(&plain, "Authorization"),
            header(&ported, "Authorization")
        );
    }

    /// The canonical form sorts and lowercases, so the order a caller happens
    /// to build its headers in cannot change the signature.
    #[test]
    fn the_order_headers_arrive_in_does_not_matter() {
        let payload = sha256_hex(b"");
        let creds = Credentials {
            access_key_id: "key",
            secret: "secret",
            region: "us-east-1",
        };
        let one = [
            ("Content-Type".to_owned(), "image/png".to_owned()),
            ("Date".to_owned(), "whenever".to_owned()),
        ];
        let other = [
            ("date".to_owned(), "whenever".to_owned()),
            ("content-type".to_owned(), "image/png".to_owned()),
        ];

        assert_eq!(
            header(
                &signed("PUT", "h", "/o", &payload, &one, &creds, MAY_24_2013),
                "Authorization"
            ),
            header(
                &signed("PUT", "h", "/o", &payload, &other, &creds, MAY_24_2013),
                "Authorization"
            ),
        );
    }
}
