//! A message the way an IMAP server describes one: its envelope, its `BODYSTRUCTURE` and each
//! part's bytes by section number.

use std::collections::BTreeMap;
use std::sync::Arc;

use jiff::fmt::rfc2822;
use kisa_contracts::redacted_debug;
use kisa_mail::headers::decode_encoded_words;
use kisa_mail::session::{BodyStructureNode, EnvelopeAddress, HeaderFields, MessageEnvelope};

/// What a mailbox holds of a message, apart from its flags and labels. Copies share it.
///
/// [`parse`](Self::parse) reads one from a whole message, which is how demo mode gets all of its
/// mail. A test that cares about one field can write it out instead.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Message {
    pub envelope: MessageEnvelope,
    /// Names and values in order, unfolded onto one line, encoded words left as sent.
    pub headers: Vec<(String, String)>,
    /// Each leaf part's bytes, still in their transfer encoding.
    pub sections: Arc<BTreeMap<String, Vec<u8>>>,
    pub size: u64,
    pub structure: Option<BodyStructureNode>,
    /// Describes the message but leaves it out of every fetch of its text.
    pub withholds_sections: bool,
}

redacted_debug!(Message {
    size,
    withholds_sections
});

impl Message {
    /// Reads what Kisa's own composer writes, which is all demo mode ever stores: ASCII headers,
    /// CRLF line ends, and nested multiparts whose boundaries differ in their first characters. It
    /// is not a general MIME parser.
    pub fn parse(raw: &[u8]) -> Self {
        let mut sections = BTreeMap::new();
        let structure = to_structure(raw, None, &mut sections);
        let headers = unfold_headers(split_entity(raw).0);

        Self {
            envelope: to_envelope(&headers),
            headers,
            sections: Arc::new(sections),
            size: raw.len() as u64,
            structure: Some(structure),
            withholds_sections: false,
        }
    }

    /// The asked fields as a header block, as `BODY[HEADER.FIELDS (...)]` is.
    pub(super) fn header_block(&self, fields: &HeaderFields) -> Option<Vec<u8>> {
        let is_asked = |name: &str| match fields {
            HeaderFields::None => false,
            HeaderFields::All => true,
            HeaderFields::Named(names) => {
                names.iter().any(|asked| asked.eq_ignore_ascii_case(name))
            }
        };

        (*fields != HeaderFields::None).then(|| {
            let mut block = String::new();

            for (name, value) in self.headers.iter().filter(|(name, _)| is_asked(name)) {
                block.extend([name, ": ", value, "\r\n"]);
            }

            block.push_str("\r\n");
            block.into_bytes()
        })
    }

    /// Whether a header field has exactly this value.
    pub(super) fn has_header(&self, name: &str, value: &str) -> bool {
        self.headers
            .iter()
            .any(|(held, text)| held.eq_ignore_ascii_case(name) && text == value)
            || (name.eq_ignore_ascii_case("message-id")
                && self.envelope.message_id.as_deref() == Some(value))
    }
}

fn find(text: &[u8], wanted: &[u8]) -> Option<usize> {
    text.windows(wanted.len()).position(|part| part == wanted)
}

/// The head and the body of a message or a part.
fn split_entity(entity: &[u8]) -> (&[u8], &[u8]) {
    find(entity, b"\r\n\r\n").map_or((entity, &[]), |end| (&entity[..end], &entity[end + 4..]))
}

fn unfold_headers(head: &[u8]) -> Vec<(String, String)> {
    let head = String::from_utf8_lossy(head);
    let mut headers: Vec<(String, String)> = Vec::new();

    for line in head.split("\r\n") {
        if line.starts_with([' ', '\t'])
            && let Some((_, value)) = headers.last_mut()
        {
            value.push_str(line);
        } else if let Some((name, value)) = line.split_once(':')
            && !name.is_empty()
        {
            headers.push((name.trim().to_owned(), value.trim().to_owned()));
        }
    }

    headers
}

fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(held, _)| held.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

/// Splits on `separator` where it is outside quotes and angle brackets.
fn split_top_level(value: &str, separator: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let (mut is_quoted, mut is_bracketed, mut is_escaped) = (false, false, false);

    for (index, character) in value.char_indices() {
        if is_escaped {
            is_escaped = false;
            continue;
        }

        match character {
            '\\' if is_quoted => is_escaped = true,
            '"' => is_quoted = !is_quoted,
            '<' | '>' if !is_quoted => is_bracketed = character == '<',
            _ if character == separator && !is_quoted && !is_bracketed => {
                parts.push(&value[start..index]);
                start = index + character.len_utf8();
            }
            _ => {}
        }
    }

    parts.push(&value[start..]);

    parts
}

/// The value after the charset and language of an RFC 2231 parameter.
fn decode_extended_value(value: &str) -> String {
    let encoded = value.rsplit('\'').next().unwrap_or(value);
    let mut bytes = Vec::with_capacity(encoded.len());
    let mut rest = encoded.as_bytes();

    while let [first, after @ ..] = rest {
        let escaped = (*first == b'%')
            .then(|| after.get(..2))
            .flatten()
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());
        bytes.push(escaped.unwrap_or(*first));
        rest = if escaped.is_some() {
            &after[2..]
        } else {
            after
        };
    }

    String::from_utf8(bytes).unwrap_or_else(|_| encoded.to_owned())
}

/// A `value; name="parameter"` field such as `Content-Type`, with names in lower case.
fn parse_parameterized(field: &str) -> (String, BTreeMap<String, String>) {
    let mut parts = split_top_level(field, ';').into_iter();
    let value = parts.next().unwrap_or_default().trim().to_ascii_lowercase();
    let parameters = parts
        .filter_map(|part| part.split_once('='))
        .map(|(name, raw)| {
            let (name, raw) = (name.trim().to_ascii_lowercase(), raw.trim());

            match name.strip_suffix('*') {
                Some(name) => (name.to_owned(), decode_extended_value(raw)),
                None => (name, unquoted(raw).unwrap_or(raw).to_owned()),
            }
        })
        .collect();

    (value, parameters)
}

fn unquoted(text: &str) -> Option<&str> {
    text.strip_prefix('"')?.strip_suffix('"')
}

fn unescaped(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut characters = text.chars().peekable();

    while let Some(character) = characters.next() {
        let escaped = (character == '\\')
            .then(|| characters.next_if(|next| matches!(next, '"' | '\\')))
            .flatten();
        plain.push(escaped.unwrap_or(character));
    }

    plain
}

fn to_address(entry: &str) -> Option<EnvelopeAddress> {
    let bracketed = entry.rfind('<').and_then(|open| {
        let close = open + entry[open..].find('>')?;

        Some((entry[..open].trim(), entry[open + 1..close].trim()))
    });
    let Some((phrase, address)) = bracketed else {
        return entry.contains('@').then(|| EnvelopeAddress {
            address: Some(entry.trim().to_owned()),
            name: None,
        });
    };
    let name = unquoted(phrase).map_or_else(|| decode_encoded_words(phrase), unescaped);

    Some(EnvelopeAddress {
        address: Some(address.to_owned()),
        name: (!name.is_empty()).then_some(name),
    })
}

fn to_envelope(headers: &[(String, String)]) -> MessageEnvelope {
    let addresses = |name| {
        split_top_level(header_value(headers, name).unwrap_or_default(), ',')
            .into_iter()
            .filter_map(to_address)
            .collect()
    };
    let text = |name| header_value(headers, name).map(ToOwned::to_owned);

    MessageEnvelope {
        bcc: addresses("bcc"),
        cc: addresses("cc"),
        date: header_value(headers, "date")
            .and_then(|date| rfc2822::parse(date).ok())
            .map(|date| date.timestamp().as_millisecond()),
        from: addresses("from"),
        in_reply_to: text("in-reply-to"),
        message_id: text("message-id"),
        reply_to: addresses("reply-to"),
        sender: Vec::new(),
        subject: header_value(headers, "subject").map(decode_encoded_words),
        to: addresses("to"),
    }
}

/// The parts between a multipart's delimiters, without preamble or epilogue.
fn split_multipart<'a>(body: &'a [u8], boundary: &str) -> Vec<&'a [u8]> {
    let delimiter = format!("\r\n--{boundary}");
    // The first delimiter may open the body, where its line break belongs to the headers.
    let mut rest = match body.strip_prefix(&delimiter.as_bytes()[2..]) {
        Some(after) => Some(after),
        None => find(body, delimiter.as_bytes()).map(|at| &body[at + delimiter.len()..]),
    };
    let mut parts = Vec::new();

    while let Some(segment) = rest {
        // The closing delimiter is `--boundary--`.
        if segment.starts_with(b"--") {
            break;
        }

        let end = find(segment, delimiter.as_bytes());
        let part = &segment[..end.unwrap_or(segment.len())];
        parts.push(find(part, b"\r\n").map_or(&[][..], |line| &part[line + 2..]));
        rest = end.map(|end| &segment[end + delimiter.len()..]);
    }

    parts
}

fn to_structure(
    entity: &[u8],
    part: Option<String>,
    sections: &mut BTreeMap<String, Vec<u8>>,
) -> BodyStructureNode {
    let (head, body) = split_entity(entity);
    let headers = unfold_headers(head);
    let (mime_type, parameters) =
        parse_parameterized(header_value(&headers, "content-type").unwrap_or("text/plain"));

    if mime_type.starts_with("multipart/")
        && let Some(boundary) = parameters.get("boundary")
    {
        let child_nodes = split_multipart(body, boundary)
            .into_iter()
            .zip(1..)
            .map(|(child, number)| {
                let number = match &part {
                    Some(part) => format!("{part}.{number}"),
                    None => number.to_string(),
                };

                to_structure(child, Some(number), sections)
            })
            .collect();

        return BodyStructureNode {
            child_nodes,
            mime_type,
            part,
            ..BodyStructureNode::default()
        };
    }

    // A single-part message's only section is "1" (RFC 3501 section 6.4.5).
    let section = part.clone().unwrap_or_else(|| "1".to_owned());
    sections.insert(section, body.to_vec());
    let (disposition, disposition_parameters) =
        parse_parameterized(header_value(&headers, "content-disposition").unwrap_or_default());
    let encoding = header_value(&headers, "content-transfer-encoding").unwrap_or("7bit");

    BodyStructureNode {
        child_nodes: Vec::new(),
        disposition: (!disposition.is_empty()).then_some(disposition),
        disposition_parameters,
        encoding: Some(encoding.to_owned()),
        id: header_value(&headers, "content-id").map(ToOwned::to_owned),
        mime_type,
        parameters,
        part,
        size: Some(body.len() as u64),
    }
}
