//! What an upload sends and what its answer means, with no host calls: the
//! plugin's glue reads the settings, asks for random bytes and the time, and
//! hands them in, so everything here can be tested natively.

use crate::sigv4::{self, Credentials, UNSIGNED_PAYLOAD};

/// How the server takes a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// `multipart/form-data`, which is what the hosts that ask for no account
    /// take.
    Form,
    /// The file as the request body, at an address that names it.
    Put,
    /// The file as the request body, to a host that names it itself.
    Post,
    /// A signed `PUT` to S3-compatible storage.
    S3,
}

impl Shape {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "form" => Some(Self::Form),
            "put" => Some(Self::Put),
            "post" => Some(Self::Post),
            "s3" => Some(Self::S3),
            _ => None,
        }
    }
}

/// The settings, read.
#[derive(Debug, Clone)]
pub struct Provider {
    pub shape: Shape,
    pub endpoint: String,
    pub file_field: String,
    pub fields: Vec<(String, String)>,
    /// The header a token goes in, when the provider wants one.
    pub header: Option<String>,
    pub access_key_id: String,
    pub region: String,
    /// The largest file, in bytes.
    pub largest: u64,
}

/// A request ready to start, short of the file itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    pub method: &'static str,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Body,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Body {
    /// The picked file, as it is.
    File,
    /// A form: this, then the file, then that.
    Around { before: Vec<u8>, after: Vec<u8> },
}

/// Random bytes in front of the file's own name.
///
/// Two people uploading `screenshot.png` must not overwrite each other, and a
/// provider addressed by path has no other way to keep them apart.
pub const PREFIX_BYTES: usize = 8;

/// Random bytes naming the boundary between the parts of a form upload.
///
/// The boundary has to be a run the file does not contain, and sixteen random
/// bytes is not a run anything contains by accident. Guessing it is not the
/// threat — the file is the user's own — so this is about collision, not
/// secrecy.
pub const BOUNDARY_BYTES: usize = 16;

/// `reqtype=fileupload, time=1h` as the host wants it, in the order it was
/// typed. A pair with no `=` is a name the user has not finished typing, not
/// a field with an empty value, so it is left out rather than sent.
pub fn parse_fields(text: &str) -> Vec<(String, String)> {
    text.split(',')
        .filter_map(|pair| {
            let (name, value) = pair.split_once('=')?;
            let name = name.trim();
            (!name.is_empty()).then(|| (name.to_owned(), value.trim().to_owned()))
        })
        .collect()
}

/// What the provider is told the file is.
///
/// Short on purpose: these are the types ircx itself previews, and claiming a
/// type for anything else would be guessing on the user's behalf about a file
/// it cannot read. Everything else is bytes, which is true.
pub fn content_type(name: &str) -> &'static str {
    match name
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        _ => "application/octet-stream",
    }
}

/// The name the file is stored under: a random prefix, then as much of the
/// user's own name as is safe to repeat back.
///
/// Path separators and control characters go, because this is interpolated
/// into a URL that is then requested. `..` would otherwise let a file name
/// choose where on the provider it lands.
pub fn object_name(file_name: &str, random: &[u8]) -> String {
    let prefix = sigv4::hex(random);
    let safe: String = file_name
        .chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '.' | '-' | '_' => c,
            _ => '-',
        })
        .collect();
    // A leading dot would make a hidden file of it on some providers, and a
    // name that was entirely unsafe characters would leave nothing at all.
    let safe = safe.trim_matches(['.', '-']);
    let safe: String = safe.chars().take(64).collect();
    match safe.is_empty() {
        true => prefix,
        false => format!("{prefix}-{safe}"),
    }
}

/// Where the file is sent. An endpoint naming `{name}` addresses the object
/// by path; one that does not is a host that names the object itself.
pub fn endpoint_for(endpoint: &str, name: &str) -> String {
    endpoint.replace("{name}", name)
}

/// The `Host` header and the path ircx will send for `url`, which is what a
/// signature has to cover: the host as written, with the port only when it
/// is not https's own, and the path with its query.
pub fn target(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix("https://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(end);
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let authority = authority.to_ascii_lowercase();
    let host = authority
        .strip_suffix(":443")
        .map(str::to_owned)
        .unwrap_or(authority);
    let path = path.split('#').next().unwrap_or_default();
    let path = match path.starts_with('/') {
        true => path.to_owned(),
        false => format!("/{path}"),
    };
    Some((host, path))
}

/// The host alone, for a sentence that names where the file was going.
pub fn host_of(url: &str) -> Option<String> {
    let (host, _) = target(url)?;
    Some(host.split(':').next().unwrap_or_default().to_owned())
}

/// The request for one file, or why there is none.
///
/// `secret` is the token or the secret access key, whichever `shape` needs,
/// read at the moment of the upload. `random` names the object, `boundary`
/// separates a form's parts, and `unix` is now, for a signature.
pub fn plan(
    provider: &Provider,
    secret: Option<&str>,
    file_name: &str,
    random: &[u8],
    boundary: &[u8],
    unix: u64,
) -> Result<Planned, String> {
    if provider.endpoint.trim().is_empty() {
        return Err(
            "No upload server is set. Enter its address in Settings → Plugins → Uploads.".into(),
        );
    }
    let stored_as = object_name(file_name, random);
    let url = endpoint_for(provider.endpoint.trim(), &stored_as);
    let Some((host, path)) = target(&url) else {
        return Err(format!(
            "{url} is not an https:// address, so nothing was sent."
        ));
    };
    let kind = content_type(file_name);
    match provider.shape {
        Shape::S3 => {
            let secret = secret.filter(|s| !s.is_empty()).ok_or(
                "The provider signs with an S3 secret access key and none is saved. Set one in \
                 Settings → Plugins → Uploads.",
            )?;
            if provider.access_key_id.trim().is_empty() {
                return Err(
                    "The provider signs with an access key id and none is set. Set one in \
                     Settings → Plugins → Uploads."
                        .into(),
                );
            }
            // Content-Type is sent, so it is signed too.
            let sent = vec![("Content-Type".to_owned(), kind.to_owned())];
            let mut headers = sent.clone();
            headers.extend(sigv4::signed(
                "PUT",
                &host,
                &path,
                UNSIGNED_PAYLOAD,
                &sent,
                &Credentials {
                    access_key_id: provider.access_key_id.trim(),
                    secret,
                    region: provider.region.trim(),
                },
                unix,
            ));
            // Signed as a PUT, so it has to be sent as one.
            Ok(Planned {
                method: "PUT",
                url,
                headers,
                body: Body::File,
            })
        }
        Shape::Put | Shape::Post => {
            let mut headers = vec![("Content-Type".to_owned(), kind.to_owned())];
            if let Some(header) = provider.header.as_deref().filter(|h| !h.is_empty()) {
                let token = secret.filter(|s| !s.is_empty()).ok_or_else(|| {
                    format!(
                        "The provider expects a {header} header and no token is saved. Set one \
                         in Settings → Plugins → Uploads, or clear the header."
                    )
                })?;
                headers.push((header.to_owned(), token.to_owned()));
            }
            Ok(Planned {
                method: if provider.shape == Shape::Put {
                    "PUT"
                } else {
                    "POST"
                },
                url,
                headers,
                body: Body::File,
            })
        }
        Shape::Form => {
            let boundary = sigv4::hex(boundary);
            let field = provider.file_field.trim();
            if field.is_empty() {
                return Err(
                    "A form upload needs the name of the field the file goes in. Set it in \
                     Settings → Plugins → Uploads."
                        .into(),
                );
            }
            let mut headers = vec![(
                "Content-Type".to_owned(),
                format!("multipart/form-data; boundary={boundary}"),
            )];
            if let Some(header) = provider.header.as_deref().filter(|h| !h.is_empty()) {
                if let Some(token) = secret.filter(|s| !s.is_empty()) {
                    headers.push((header.to_owned(), token.to_owned()));
                }
            }
            let (before, after) = form_around(&provider.fields, field, &stored_as, kind, &boundary);
            Ok(Planned {
                method: "POST",
                url,
                headers,
                body: Body::Around { before, after },
            })
        }
    }
}

/// The text either side of the file in a `multipart/form-data` body: the
/// fields the host wants told, the file's own part header, and the end.
///
/// Nothing here is escaped, because nothing here can be: a quote or a line
/// break inside a header would end the part early and let the rest be read
/// as another one. They are dropped instead, by `field_safe`, which is the
/// only answer that keeps the request a request.
pub fn form_around(
    fields: &[(String, String)],
    file_field: &str,
    filename: &str,
    content_type: &str,
    boundary: &str,
) -> (Vec<u8>, Vec<u8>) {
    let mut before = String::new();
    for (name, value) in fields {
        before.push_str(&format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"\r\n\r\n{}\r\n",
            field_safe(name),
            field_safe(value)
        ));
    }
    before.push_str(&format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"; filename=\"{}\"\r\n\
         Content-Type: {content_type}\r\n\r\n",
        field_safe(file_field),
        field_safe(filename)
    ));
    let after = format!("\r\n--{boundary}--\r\n");
    (before.into_bytes(), after.into_bytes())
}

/// What is left of a field name or value once the characters that would end
/// a header are gone.
fn field_safe(text: &str) -> String {
    text.chars()
        .filter(|c| !matches!(c, '"' | '\r' | '\n' | '\0'))
        .collect()
}

/// The address the file now has.
///
/// A `201 Created` names it in `Location`, which is what that status is for.
/// Otherwise a provider that answered with a URL is believed — that is the
/// whole of what a POST host's reply is for. One that answered with nothing
/// has stored the object where it was put, so the request URL is the answer.
pub fn link_from(status: u16, location: Option<&str>, reply: &str, request_url: &str) -> String {
    let is_url = |text: &str| text.starts_with("https://") || text.starts_with("http://");
    if let Some(location) = location
        .map(str::trim)
        .filter(|l| status == 201 && is_url(l))
    {
        return location.to_owned();
    }
    let answer = reply.trim();
    match is_url(answer) {
        true => answer.to_owned(),
        false => request_url.to_owned(),
    }
}

/// Why the provider would not take it, for whoever has to fix it, or `None`
/// for a status that means it did.
///
/// A redirect is not followed — ircx follows none for a plugin — and is not a
/// success either: following it would put the user's file on a host they
/// never chose. The address it named is the one to set.
pub fn refusal(name: &str, host: &str, status: u16, location: Option<&str>) -> Option<String> {
    match status {
        200..=299 => None,
        300..=399 => Some(match location {
            Some(to) => format!(
                "{host} redirected the upload of {name} to {to}, and Uploads will not send a file \
                 somewhere you did not choose. Set the address it redirected to in Settings → \
                 Plugins → Uploads."
            ),
            None => format!("{host} redirected the upload of {name}, and Uploads does not follow."),
        }),
        401 | 403 => Some(format!(
            "{host} would not accept the credential ({status}). Check the header and token in \
             Settings → Plugins → Uploads."
        )),
        413 => Some(format!(
            "{host} refused {name} as too large for it to store."
        )),
        status => Some(format!("{host} refused {name} with HTTP {status}.")),
    }
}

/// Why the address will not open for whoever it is sent to, or `None`.
///
/// A stored object is not a readable one: an S3 bucket is private until
/// somebody makes it otherwise. A `HEAD` asks the server without fetching the
/// file, and a server that will not answer one says nothing either way.
pub fn unreadable(status: u16) -> Option<String> {
    match status {
        200..=399 => None,
        401 | 403 => Some(format!(
            "The file was stored, but the address is not public ({status}), so this link will \
             not open for anyone you send it to. Allow public reads on the bucket, or send a \
             link you made elsewhere."
        )),
        status => Some(format!(
            "The file was stored, but the address answered HTTP {status}, so this link may not \
             open for anyone you send it to."
        )),
    }
}

/// A file too large for the setting, said in whole megabytes rounded up:
/// 25.5 MB reported as "25 MB" reads as a contradiction of the limit it hit.
pub fn too_large(name: &str, size: u64, largest: u64) -> Option<String> {
    (size > largest).then(|| {
        format!(
            "{name} is {} MB, and Uploads is set to send files up to {} MB.",
            size.div_ceil(1024 * 1024),
            largest / (1024 * 1024)
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(shape: Shape) -> Provider {
        Provider {
            shape,
            endpoint: "https://files.example.com/{name}".into(),
            file_field: "fileToUpload".into(),
            fields: vec![("reqtype".into(), "fileupload".into())],
            header: None,
            access_key_id: "AKID".into(),
            region: "us-east-1".into(),
            largest: 25 << 20,
        }
    }

    fn header<'a>(planned: &'a Planned, name: &str) -> Option<&'a str> {
        planned
            .headers
            .iter()
            .find(|(held, _)| held.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// The name is interpolated into a URL that is then requested, so a file
    /// called `../../etc/passwd` must not choose where on the provider it
    /// lands.
    #[test]
    fn a_name_cannot_climb_out_of_where_it_was_put() {
        let name = object_name("../../etc/passwd", &[0xab, 0xcd]);
        assert!(!name.contains('/'), "{name}");
        assert!(!name.contains(".."), "{name}");
        assert!(name.starts_with("abcd-"), "{name}");
    }

    #[test]
    fn the_users_own_name_survives_where_it_is_safe() {
        assert_eq!(
            object_name("holiday-photo.png", &[0x01]),
            "01-holiday-photo.png"
        );
    }

    /// Two people uploading `screenshot.png` must not overwrite each other.
    #[test]
    fn the_same_name_twice_is_two_objects() {
        assert_ne!(
            object_name("screenshot.png", &[0x01, 0x02]),
            object_name("screenshot.png", &[0x03, 0x04])
        );
    }

    #[test]
    fn a_name_that_was_entirely_unsafe_still_leaves_something() {
        assert_eq!(object_name("///", &[0xff]), "ff");
    }

    #[test]
    fn a_long_name_is_cut_rather_than_sent_whole() {
        let name = object_name(&"a".repeat(400), &[0x00]);
        assert!(name.len() <= 3 + 64, "{name}");
    }

    #[test]
    fn an_endpoint_naming_the_object_gets_the_name() {
        assert_eq!(
            endpoint_for("https://files.example.com/{name}", "01-a.png"),
            "https://files.example.com/01-a.png"
        );
    }

    /// A host that names the object itself takes the file at a fixed address.
    #[test]
    fn an_endpoint_without_a_name_is_used_as_it_stands() {
        assert_eq!(endpoint_for("https://0x0.st", "01-a.png"), "https://0x0.st");
    }

    #[test]
    fn a_provider_that_answered_with_a_url_is_believed() {
        assert_eq!(
            link_from(
                200,
                None,
                "  https://files.example.com/x.png\n",
                "https://put.example.com/y"
            ),
            "https://files.example.com/x.png"
        );
    }

    /// A `204` says the object is where it was put, so the request URL is the
    /// answer — which is the ordinary case for storage addressed by path.
    #[test]
    fn a_provider_that_answered_with_nothing_leaves_the_link_where_it_put_it() {
        assert_eq!(
            link_from(204, None, "", "https://put.example.com/y"),
            "https://put.example.com/y"
        );
    }

    #[test]
    fn a_reply_that_is_not_a_url_is_not_treated_as_one() {
        assert_eq!(
            link_from(200, None, "stored ok", "https://put.example.com/y"),
            "https://put.example.com/y"
        );
    }

    /// What a 201 is for: the address the object now has.
    #[test]
    fn a_created_reply_is_read_from_its_location() {
        assert_eq!(
            link_from(
                201,
                Some("https://files.example.com/x.png"),
                "",
                "https://put.example.com/y"
            ),
            "https://files.example.com/x.png"
        );
        assert_eq!(
            link_from(
                200,
                Some("https://elsewhere.example/z"),
                "",
                "https://put.example.com/y"
            ),
            "https://put.example.com/y",
            "a Location on any other status says nothing about the file"
        );
    }

    /// Following it would put the user's file on a host they never chose.
    #[test]
    fn a_redirect_is_a_refusal_that_names_where_it_went() {
        let said = refusal(
            "a.png",
            "files.example.com",
            302,
            Some("https://elsewhere.example.com/x"),
        )
        .expect("a refusal");
        assert!(said.contains("https://elsewhere.example.com/x"), "{said}");
        assert!(said.contains("Settings"), "{said}");
    }

    #[test]
    fn a_refused_credential_says_so_and_where_to_fix_it() {
        let said = refusal("a.png", "files.example.com", 403, None).expect("a refusal");
        assert!(said.contains("credential"), "{said}");
        assert!(said.contains("Settings"), "{said}");
    }

    #[test]
    fn a_provider_that_thinks_it_too_large_says_that_rather_than_a_number() {
        let said = refusal("a.png", "files.example.com", 413, None).expect("a refusal");
        assert_eq!(
            said,
            "files.example.com refused a.png as too large for it to store."
        );
    }

    #[test]
    fn any_other_refusal_names_what_it_can() {
        assert_eq!(
            refusal("a.png", "files.example.com", 500, None).as_deref(),
            Some("files.example.com refused a.png with HTTP 500.")
        );
        assert_eq!(refusal("a.png", "files.example.com", 201, None), None);
    }

    #[test]
    fn a_private_bucket_is_named_as_the_reason_the_link_will_not_open() {
        assert!(unreadable(403).is_some_and(|said| said.contains("not public")));
        assert_eq!(unreadable(200), None);
        assert_eq!(unreadable(302), None);
        assert!(unreadable(404).is_some());
    }

    #[test]
    fn the_host_is_read_out_of_the_endpoint() {
        assert_eq!(
            host_of("https://catbox.moe/user/api.php").as_deref(),
            Some("catbox.moe")
        );
        assert_eq!(
            host_of("https://S3.example.com:9000/b/{name}").as_deref(),
            Some("s3.example.com")
        );
    }

    #[test]
    fn the_type_is_claimed_only_for_what_the_client_itself_previews() {
        assert_eq!(content_type("a.PNG"), "image/png");
        assert_eq!(content_type("a.jpeg"), "image/jpeg");
        assert_eq!(content_type("a.tar.gz"), "application/octet-stream");
    }

    /// The host header a signature covers is the one sent: no port for
    /// https's own, the port for any other.
    #[test]
    fn the_signed_target_is_the_one_sent() {
        assert_eq!(
            target("https://s3.example.com/b/o?x=1#frag"),
            Some(("s3.example.com".into(), "/b/o?x=1".into()))
        );
        assert_eq!(
            target("https://s3.example.com:443/b"),
            Some(("s3.example.com".into(), "/b".into()))
        );
        assert_eq!(
            target("https://s3.example.com:9000"),
            Some(("s3.example.com:9000".into(), "/".into()))
        );
        assert_eq!(target("http://s3.example.com/b"), None);
        assert_eq!(target("https://user@evil.example/b"), None);
    }

    #[test]
    fn fields_are_read_in_the_order_typed() {
        assert_eq!(
            parse_fields("reqtype=fileupload, time=1h, unfinished, =x"),
            vec![
                ("reqtype".to_owned(), "fileupload".to_owned()),
                ("time".to_owned(), "1h".to_owned()),
            ]
        );
    }

    #[test]
    fn a_form_upload_carries_the_fields_the_host_wants() {
        let (before, after) = form_around(
            &[
                ("reqtype".into(), "fileupload".into()),
                ("time".into(), "1h".into()),
            ],
            "fileToUpload",
            "01-a.png",
            "image/png",
            "B",
        );
        let before = String::from_utf8(before).expect("text");
        assert_eq!(
            before,
            "--B\r\nContent-Disposition: form-data; name=\"reqtype\"\r\n\r\nfileupload\r\n\
             --B\r\nContent-Disposition: form-data; name=\"time\"\r\n\r\n1h\r\n\
             --B\r\nContent-Disposition: form-data; name=\"fileToUpload\"; filename=\"01-a.png\"\r\n\
             Content-Type: image/png\r\n\r\n"
        );
        assert_eq!(after, b"\r\n--B--\r\n");
    }

    /// The fields are the user's own text going into headers. A quote or a
    /// line break would end the part early and let the rest be read as
    /// another one.
    #[test]
    fn a_field_cannot_open_a_part_of_its_own() {
        let (before, after) = form_around(
            &[(
                "reqtype".into(),
                "x\r\n--abcd1234\r\nContent-Disposition: form-data; name=\"sneak\"".into(),
            )],
            "file",
            "01-a.png",
            "image/png",
            "abcd1234",
        );
        let body = [before, b"x".to_vec(), after].concat();
        let body = String::from_utf8(body).expect("text");

        // A delimiter only counts where a line ended before it, so what is
        // left of the value sits inside its own part as text: two delimiters,
        // the one opening the file part and the one closing the body.
        assert_eq!(body.matches("\r\n--abcd1234").count(), 2, "{body}");
        assert!(
            !body.contains("\r\nContent-Disposition: form-data; name=\"sneak\""),
            "{body}"
        );
    }

    #[test]
    fn a_form_goes_to_the_endpoint_as_a_post() {
        let mut form = provider(Shape::Form);
        form.endpoint = "https://catbox.moe/user/api.php".into();
        let planned = plan(&form, None, "a.png", &[1], &[0xaa], 0).expect("planned");
        assert_eq!(planned.method, "POST");
        assert_eq!(planned.url, "https://catbox.moe/user/api.php");
        assert_eq!(
            header(&planned, "content-type"),
            Some("multipart/form-data; boundary=aa")
        );
        assert!(matches!(planned.body, Body::Around { .. }));
    }

    #[test]
    fn a_put_names_the_object_and_carries_the_token() {
        let mut put = provider(Shape::Put);
        put.header = Some("Authorization".into());
        let planned = plan(&put, Some("Bearer t"), "a.png", &[1], &[2], 0).expect("planned");
        assert_eq!(planned.method, "PUT");
        assert_eq!(planned.url, "https://files.example.com/01-a.png");
        assert_eq!(header(&planned, "authorization"), Some("Bearer t"));
        assert_eq!(header(&planned, "content-type"), Some("image/png"));
        assert_eq!(planned.body, Body::File);
    }

    #[test]
    fn a_header_without_a_token_is_refused() {
        let mut post = provider(Shape::Post);
        post.header = Some("Authorization".into());
        let refused = plan(&post, None, "a.png", &[1], &[2], 0).expect_err("refused");
        assert!(refused.contains("Authorization header"), "{refused}");
    }

    #[test]
    fn a_provider_that_needs_nothing_sends_no_credential() {
        let planned = plan(&provider(Shape::Post), None, "a.png", &[1], &[2], 0).expect("planned");
        assert_eq!(header(&planned, "authorization"), None);
    }

    #[test]
    fn a_signer_without_a_secret_is_refused() {
        let refused =
            plan(&provider(Shape::S3), None, "a.png", &[1], &[2], 0).expect_err("refused");
        assert!(refused.contains("secret access key"), "{refused}");
    }

    #[test]
    fn a_signed_upload_is_a_put_with_its_signature() {
        let planned = plan(
            &provider(Shape::S3),
            Some("secret"),
            "a.png",
            &[1],
            &[2],
            1_369_353_600,
        )
        .expect("planned");
        assert_eq!(planned.method, "PUT");
        assert_eq!(
            header(&planned, "x-amz-content-sha256"),
            Some("UNSIGNED-PAYLOAD")
        );
        assert_eq!(header(&planned, "x-amz-date"), Some("20130524T000000Z"));
        let authorization = header(&planned, "authorization").expect("signed");
        assert!(
            authorization.starts_with("AWS4-HMAC-SHA256 Credential=AKID/20130524/us-east-1/s3/"),
            "{authorization}"
        );
        assert!(
            authorization
                .contains("SignedHeaders=content-type;host;x-amz-content-sha256;x-amz-date"),
            "{authorization}"
        );
    }

    #[test]
    fn no_address_is_said_rather_than_sent() {
        let mut empty = provider(Shape::Put);
        empty.endpoint = " ".into();
        assert!(plan(&empty, None, "a.png", &[1], &[2], 0).is_err());
        empty.endpoint = "http://plain.example.com/{name}".into();
        let refused = plan(&empty, None, "a.png", &[1], &[2], 0).expect_err("refused");
        assert!(refused.contains("https://"), "{refused}");
    }

    #[test]
    fn a_file_over_the_setting_is_refused_in_whole_megabytes() {
        let said = too_large("big.iso", (25 << 20) + 1, 25 << 20).expect("too large");
        assert_eq!(
            said,
            "big.iso is 26 MB, and Uploads is set to send files up to 25 MB."
        );
        assert_eq!(too_large("ok.png", 25 << 20, 25 << 20), None);
    }
}
