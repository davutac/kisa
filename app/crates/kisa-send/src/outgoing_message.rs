//! Builds the RFC 5322 message Kisa hands to an SMTP server.
//!
//! Everything here may carry text from the user or from a message being answered, which is
//! hostile, so every header value is stripped of line breaks and encoded, and every line stays far
//! below the 998-octet limit.

mod header;
mod quoting;

use std::collections::HashSet;
use std::fmt::Write as _;
use std::hash::Hash;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use kisa_contracts::{HtmlAndText, redacted_debug};
use kisa_html::{collect_referenced_content_ids, normalize_content_id};
use kisa_mail::smtp::SmtpEnvelope;
use uuid::Uuid;

pub(crate) use header::is_media_type;
pub use header::is_sendable_address;
use header::{
    address_header, header_text, is_message_id, parameter, rfc5322_date, safe_content_id,
    safe_media_type,
};
pub use quoting::{QuotedMessage, forward_body, forward_subject, reply_body, reply_subject};

const CRLF: &str = "\r\n";
const BASE64_LINE: usize = 76;

#[derive(Clone, PartialEq, Eq)]
pub struct OutgoingAddress {
    pub address: String,
    pub name: Option<String>,
}

redacted_debug!(OutgoingAddress {});

#[derive(Clone, PartialEq, Eq)]
pub struct OutgoingAttachment {
    pub bytes: Arc<[u8]>,
    pub content_id: Option<String>,
    pub filename: String,
    pub media_type: String,
}

redacted_debug!(OutgoingAttachment {});

#[derive(Clone)]
pub struct OutgoingMessage {
    pub attachments: Vec<OutgoingAttachment>,
    pub bcc: Vec<OutgoingAddress>,
    pub body: HtmlAndText,
    pub cc: Vec<OutgoingAddress>,
    pub date: jiff::Timestamp,
    pub from: OutgoingAddress,
    /// Message ids without angle brackets, as the cache keeps them.
    pub in_reply_to: Option<String>,
    pub message_id: String,
    pub references: Vec<String>,
    pub subject: String,
    pub to: Vec<OutgoingAddress>,
}

redacted_debug!(OutgoingMessage {});

pub struct ComposedMessage {
    /// Every recipient, Bcc included.
    pub envelope: SmtpEnvelope,
    pub message_id: String,
    /// What goes to the server: no Bcc header, so no recipient learns of it.
    pub transmitted: Arc<[u8]>,
    /// The headers of the Sent copy, which show the sender whom they Bcc'd.
    sent_headers: String,
    /// Where the content, the same in both, starts in `transmitted`.
    content_start: usize,
}

redacted_debug!(ComposedMessage {});

impl ComposedMessage {
    /// The copy kept in Sent.
    pub fn sent_copy(&self) -> Vec<u8> {
        [
            self.sent_headers.as_bytes(),
            &self.transmitted[self.content_start..],
        ]
        .concat()
    }
}

pub fn compose_message(message: &OutgoingMessage) -> ComposedMessage {
    let headers = header_lines(message, false);
    let content_start = headers.len();
    let mut transmitted = headers;
    write_content(
        &mut transmitted,
        message,
        &Uuid::new_v4().simple().to_string(),
    );
    transmitted.push_str(CRLF);

    let recipients = [&message.to, &message.cc, &message.bcc];

    ComposedMessage {
        envelope: SmtpEnvelope {
            from: message.from.address.clone(),
            to: unique(
                recipients
                    .into_iter()
                    .flatten()
                    .map(|to| to.address.clone()),
            ),
        },
        message_id: message.message_id.clone(),
        transmitted: transmitted.into_bytes().into(),
        sent_headers: header_lines(message, true),
        content_start,
    }
}

/// A new Message-ID at the sender's domain, without angle brackets.
pub fn new_message_id(from_address: &str) -> String {
    let domain = from_address
        .rsplit_once('@')
        .map_or(from_address, |(_, domain)| domain);
    let domain = if is_message_id(domain) {
        domain
    } else {
        "kisa.invalid"
    };

    format!("{}@{domain}", Uuid::new_v4())
}

fn header_lines(message: &OutgoingMessage, with_bcc: bool) -> String {
    let mut lines = vec![format!("Date: {}", rfc5322_date(message.date))];
    lines.extend(address_header("From", std::slice::from_ref(&message.from)));
    lines.extend(address_header("To", &message.to));
    lines.extend(address_header("Cc", &message.cc));

    if with_bcc {
        lines.extend(address_header("Bcc", &message.bcc));
    }

    lines.push(format!("Subject: {}", header_text(&message.subject)));
    lines.push(format!("Message-ID: <{}>", message.message_id));

    if let Some(parent) = message
        .in_reply_to
        .as_deref()
        .filter(|id| is_message_id(id))
    {
        lines.push(format!("In-Reply-To: <{parent}>"));
    }

    let references = unique(message.references.iter().filter(|id| is_message_id(id)));

    if !references.is_empty() {
        let references: Vec<_> = references.iter().map(|id| format!("<{id}>")).collect();
        lines.push(format!("References: {}", references.join("\r\n ")));
    }

    lines.push("MIME-Version: 1.0".to_owned());

    lines.join(CRLF) + CRLF
}

/// Body and attachments. Images the HTML refers to by `cid:` sit with the body in
/// multipart/related; the rest are ordinary attachments.
fn write_content(out: &mut String, message: &OutgoingMessage, seed: &str) {
    let referenced = collect_referenced_content_ids(&message.body.html);
    let mut inline = Vec::new();
    let mut regular = Vec::new();

    for attachment in &message.attachments {
        let content_id = attachment
            .content_id
            .as_deref()
            .and_then(safe_content_id)
            .filter(|id| referenced.contains(&normalize_content_id(id)));

        match content_id {
            Some(content_id) => inline.push((attachment, content_id)),
            None => regular.push(attachment),
        }
    }

    // Folded base64 takes 78 characters for 57 bytes, so half as much again always holds it.
    let attached: usize = message.attachments.iter().map(|a| a.bytes.len()).sum();
    out.reserve(attached / 2 * 3 + (message.body.html.len() + message.body.text.len()) * 3 / 2);

    let write_related = |out: &mut String| {
        if inline.is_empty() {
            write_alternative(out, &message.body, seed);
            return;
        }

        write_multipart(out, "related", &format!("rel_{seed}"), |out, next| {
            next(out);
            write_alternative(out, &message.body, seed);

            for (attachment, content_id) in &inline {
                next(out);
                write_attachment(out, attachment, Some(content_id));
            }
        });
    };

    if regular.is_empty() {
        write_related(out);
        return;
    }

    write_multipart(out, "mixed", &format!("mix_{seed}"), |out, next| {
        next(out);
        write_related(out);

        for attachment in &regular {
            next(out);
            write_attachment(out, attachment, None);
        }
    });
}

fn write_alternative(out: &mut String, body: &HtmlAndText, seed: &str) {
    write_multipart(out, "alternative", &format!("alt_{seed}"), |out, next| {
        next(out);
        write_text(out, "text/plain", &body.text);
        next(out);
        write_text(out, "text/html", &body.html);
    });
}

/// `parts` calls the function it is given before each part it writes.
fn write_multipart(
    out: &mut String,
    kind: &str,
    boundary: &str,
    parts: impl FnOnce(&mut String, &dyn Fn(&mut String)),
) {
    let _ = write!(
        out,
        "Content-Type: multipart/{kind};\r\n boundary=\"{boundary}\"\r\n"
    );
    parts(out, &|out| {
        let _ = write!(out, "\r\n--{boundary}\r\n");
    });
    let _ = write!(out, "\r\n--{boundary}--");
}

fn write_text(out: &mut String, media_type: &str, content: &str) {
    let _ = write!(
        out,
        "Content-Type: {media_type}; charset=UTF-8\r\nContent-Transfer-Encoding: base64\r\n\r\n"
    );
    write_base64(out, content.as_bytes());
}

fn write_attachment(out: &mut String, attachment: &OutgoingAttachment, content_id: Option<&str>) {
    let _ = write!(
        out,
        "Content-Type: {};\r\n {}\r\nContent-Transfer-Encoding: base64\r\n\
         Content-Disposition: {};\r\n {}\r\n",
        safe_media_type(&attachment.media_type),
        parameter("name", &attachment.filename),
        if content_id.is_some() {
            "inline"
        } else {
            "attachment"
        },
        parameter("filename", &attachment.filename),
    );

    if let Some(content_id) = content_id {
        let _ = write!(out, "Content-ID: <{content_id}>\r\n");
    }

    out.push_str(CRLF);
    write_base64(out, &attachment.bytes);
}

fn write_base64(out: &mut String, bytes: &[u8]) {
    for (index, line) in bytes.chunks(BASE64_LINE / 4 * 3).enumerate() {
        if index > 0 {
            out.push_str(CRLF);
        }

        BASE64.encode_string(line, out);
    }
}

/// Each value once, in the order they first come.
fn unique<T: Clone + Eq + Hash>(values: impl Iterator<Item = T>) -> Vec<T> {
    let mut seen = HashSet::new();

    values.filter(|value| seen.insert(value.clone())).collect()
}
