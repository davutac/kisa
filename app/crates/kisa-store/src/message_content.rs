//! What the cache stores of a message's fetched parts: gzipped HTML, a plain rendition for search,
//! the list snippet, and where a one-time code stands in it.

pub mod sender_authentication;

use std::io::{Read, Write};
use std::sync::LazyLock;

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use kisa_contracts::redacted_debug;
use kisa_mail::ids::MessageId;
use kisa_mail::store::{DialectKind, MessageBodies, MessageHeader, MessagePart};
use kisa_text::body_code::find_body_code;
use kisa_text::html_text::to_index_text;
use kisa_text::otp::{is_otp_header, retain_valid_otp_headers};
use kisa_text::preview::to_snippet;
use regex::Regex;
use serde::{Deserialize, Serialize};

use sender_authentication::is_authenticated_sender;

/// Bumped when the stored representation of a body changes.
pub const MAIL_BODY_SCHEMA_VERSION: i64 = 1;

/// Anything that would make the reader reach the network. The message view's own policy is the
/// enforcement boundary, and it scans again before offering to show images, so this stored flag
/// only has to be close. Tag scans stop at the next `<`, which keeps a body of unclosed `<img` tags
/// to one pass.
static REMOTE_REFERENCE: LazyLock<Regex> = LazyLock::new(|| {
    // JavaScript's `\s`: U+FEFF counts and U+0085 does not.
    let space = r"[[\s\x{FEFF}]--[\x{85}]]*";

    Regex::new(&format!(
        r#"(?i)<img[^<>]+src{space}={space}["']?https?:|<img[^<>]+srcset{space}=|url\({space}["']?https?:"#
    ))
    .expect("the pattern for remote references compiles")
});

/// An attachment as `mail_messages.attachments` holds it. The fields are in the order the
/// TypeScript app writes them.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredMailAttachment {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_id: Option<String>,
    /// `attachment` or `inline`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disposition: Option<String>,
    /// The part's transfer encoding, removed when the bytes are fetched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encoding: Option<String>,
    pub filename: String,
    pub media_type: String,
    /// The IMAP section the bytes are fetched from when the user opens it.
    pub section: String,
    pub size: u64,
}

redacted_debug!(StoredMailAttachment {
    disposition,
    encoding,
    media_type,
    section,
    size
});

impl StoredMailAttachment {
    /// A listed attachment, as opposed to an unnamed inline image.
    pub fn is_listed(&self) -> bool {
        !self.filename.is_empty() || self.disposition.as_deref() == Some("attachment")
    }
}

impl From<&MessagePart> for StoredMailAttachment {
    fn from(part: &MessagePart) -> Self {
        Self {
            content_id: part.content_id.clone(),
            disposition: part
                .disposition
                .map(|disposition| disposition.as_str().to_owned()),
            encoding: part.encoding.clone(),
            filename: part.filename.clone(),
            media_type: part.mime_type.clone(),
            section: part.section.clone(),
            size: part.size,
        }
    }
}

/// What is known of a message before its body is.
pub struct BodyContext<'a> {
    pub dialect: DialectKind,
    pub from_address: &'a str,
    pub subject: &'a str,
}

/// The body columns of one message.
pub struct PreparedBody {
    pub message_id: MessageId,
    /// Valid OTP fields only: see [`validate_otp_headers`].
    pub headers: Vec<MessageHeader>,
    /// `None` when the parts could not be read; the message keeps its metadata.
    pub content: Option<BodyContent>,
}

redacted_debug!(PreparedBody { message_id });

pub struct BodyContent {
    pub attachments: Vec<StoredMailAttachment>,
    /// Gzipped.
    pub html: Option<Vec<u8>>,
    pub text: String,
    /// Where a one-time code starts in `text`, in UTF-16 units.
    pub code_offset: Option<usize>,
    pub has_blocked_remote_images: bool,
    pub sender_authenticated: bool,
    pub snippet: String,
}

redacted_debug!(BodyContent {
    attachments,
    has_blocked_remote_images,
    sender_authenticated
});

impl BodyContent {
    pub fn has_attachments(&self) -> bool {
        self.attachments.iter().any(StoredMailAttachment::is_listed)
    }
}

/// Turns fetched text parts into what the cache stores. Most mail has no `text/plain` part, so the
/// text for search comes from the HTML. Message HTML is stored as received; the isolated message
/// view is what makes it safe to show.
///
/// It parses and compresses what a sender wrote, so it runs before a transaction is taken and off
/// the threads that serve sockets and the UI.
pub fn prepare_body(body: MessageBodies, context: &BodyContext<'_>) -> PreparedBody {
    let may_guess_code = may_guess_code(&body);
    let mut headers = body.headers;
    validate_otp_headers(&mut headers);

    if body.failed {
        return PreparedBody {
            message_id: body.message_id,
            headers,
            content: None,
        };
    }

    let html = body.html.as_deref();
    let text = html.map_or_else(|| body.text.unwrap_or_default(), to_index_text);
    let attachments = body
        .structure
        .iter()
        .flat_map(|structure| &structure.attachments)
        .map(StoredMailAttachment::from)
        .collect();

    let mut content = BodyContent {
        attachments,
        html: html.map(gzip),
        code_offset: None,
        has_blocked_remote_images: html.is_some_and(|html| REMOTE_REFERENCE.is_match(html)),
        // Only Gmail's receiving servers are trusted to have authenticated a sender: the same
        // header in mail delivered elsewhere was written by the sender. Other providers report
        // unauthenticated until their header is verified.
        sender_authenticated: context.dialect == DialectKind::Gmail
            && is_authenticated_sender(context.from_address, &headers),
        snippet: to_snippet(&text),
        text,
    };

    if may_guess_code && !content.has_attachments() {
        content.code_offset = find_body_code(context.subject, &content.text, html);
    }

    PreparedBody {
        message_id: body.message_id,
        headers,
        content: Some(content),
    }
}

/// Whether a code may be looked for in the body at all. A malformed or duplicate structured field
/// is never reinterpreted as a guess, a field dropped from a truncated block might have been one,
/// and mail to a list is no sign-in mail. Judged on the headers as they arrived, before the invalid
/// fields are dropped.
fn may_guess_code(body: &MessageBodies) -> bool {
    !body.headers_truncated
        && !body.headers.iter().any(|header| {
            is_otp_header(&header.name)
                || header.name.eq_ignore_ascii_case("list-id")
                || header.name.eq_ignore_ascii_case("list-unsubscribe")
        })
}

/// Drops every OTP field unless together they are one valid field. The thread projection relies on
/// every stored OTP field being valid.
pub fn validate_otp_headers(headers: &mut Vec<MessageHeader>) {
    retain_valid_otp_headers(headers, |header| (&header.name, &header.value));
}

fn gzip(html: &str) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    let written = encoder.write_all(html.as_bytes());

    written
        .and_then(|()| encoder.finish())
        .expect("writing to memory does not fail")
}

/// The HTML of a stored body. `None` when the bytes are not a whole gzip stream.
pub fn read_stored_html(stored: &[u8]) -> Option<String> {
    let mut html = Vec::new();
    GzDecoder::new(stored).read_to_end(&mut html).ok()?;

    Some(match String::from_utf8(html) {
        Ok(html) => html,
        Err(error) => String::from_utf8_lossy(error.as_bytes()).into_owned(),
    })
}
