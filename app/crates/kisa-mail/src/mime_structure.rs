//! Planning which parts of a message are its body and which are attachments.
//!
//! `BodyStructureNode`, what this reads, is in [`session`](crate::session); `MessagePart` and
//! `MessageStructure`, what it makes, are in [`store`](crate::store).

use kisa_text::{utf16, whitespace};

pub use crate::session::BodyStructureNode;
pub use crate::store::{MessagePart, MessagePartKind, MessageStructure, PartDisposition};

/// What a hostile structure can cost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MimeLimits {
    pub max_depth: usize,
    /// In UTF-16 units.
    pub max_filename_length: usize,
    pub max_parts: usize,
    pub max_text_bytes: u64,
    pub max_text_part_bytes: u64,
}

impl Default for MimeLimits {
    fn default() -> Self {
        Self {
            max_depth: 16,
            max_filename_length: 255,
            max_parts: 500,
            max_text_bytes: 8 * 1024 * 1024,
            max_text_part_bytes: 5 * 1024 * 1024,
        }
    }
}

/// Decides which parts are fetched as the message's text and which stay on the server. Past a
/// limit a subtree is dropped, and a text part that does not fit is offered as an attachment.
pub fn plan_message_structure(root: &BodyStructureNode, limits: MimeLimits) -> MessageStructure {
    let mut plan = Plan {
        limits,
        part_count: 0,
        text_bytes: 0,
        truncated: false,
    };
    let root = plan
        .visit(root, 0)
        .unwrap_or_else(|| container("multipart/mixed".into(), String::new(), Vec::new()));

    let mut leaves = Vec::new();
    collect_leaves(&root, &mut leaves);
    let of_kind = |kind: MessagePartKind| {
        leaves
            .iter()
            .filter(|part| part.kind == kind)
            .map(|part| (*part).clone())
            .collect()
    };

    MessageStructure {
        attachments: of_kind(MessagePartKind::Attachment),
        bodies: of_kind(MessagePartKind::Body),
        root,
        truncated: plan.truncated,
    }
}

/// A walk over the tree, with what it has spent of the limits so far.
struct Plan {
    limits: MimeLimits,
    part_count: usize,
    text_bytes: u64,
    truncated: bool,
}

impl Plan {
    fn visit(&mut self, node: &BodyStructureNode, depth: usize) -> Option<MessagePart> {
        if self.part_count >= self.limits.max_parts {
            self.truncated = true;

            return None;
        }

        self.part_count += 1;

        let mime_type = normalize_type(&node.mime_type);
        let is_multipart = mime_type.starts_with("multipart/");
        let section = match &node.part {
            Some(section) => section.clone(),
            // A single-part message's only section is "1" (RFC 3501 section 6.4.5).
            None if depth == 0 && !is_multipart => "1".into(),
            None => String::new(),
        };

        if !is_multipart {
            return Some(self.leaf(node, mime_type, section));
        }

        if depth >= self.limits.max_depth {
            self.truncated = true;

            return Some(container(mime_type, section, Vec::new()));
        }

        let mut parts: Vec<MessagePart> = node
            .child_nodes
            .iter()
            .filter_map(|child| self.visit(child, depth + 1))
            .collect();

        if mime_type == "multipart/alternative" {
            prefer_html(&mut parts);
        }

        Some(container(mime_type, section, parts))
    }

    fn leaf(
        &mut self,
        node: &BodyStructureNode,
        mime_type: String,
        section: String,
    ) -> MessagePart {
        let filename = clean_filename(
            node.disposition_parameters
                .get("filename")
                .or_else(|| node.parameters.get("name"))
                .map_or("", String::as_str),
            self.limits.max_filename_length,
        );
        let disposition = to_disposition(node.disposition.as_deref());
        let size = node.size.unwrap_or_default();

        let is_text = matches!(mime_type.as_str(), "text/html" | "text/plain")
            && filename.is_empty()
            && disposition != Some(PartDisposition::Attachment);
        let fits = is_text
            && size <= self.limits.max_text_part_bytes
            && self.text_bytes + size <= self.limits.max_text_bytes;

        if fits {
            self.text_bytes += size;
        } else if is_text {
            self.truncated = true;
        }

        MessagePart {
            charset: node.parameters.get("charset").cloned(),
            content_id: clean_content_id(node.id.as_deref()),
            disposition,
            encoding: node
                .encoding
                .as_deref()
                .map(|encoding| whitespace::trim(encoding).to_lowercase()),
            filename,
            kind: if fits {
                MessagePartKind::Body
            } else {
                MessagePartKind::Attachment
            },
            mime_type,
            parts: Vec::new(),
            section,
            size,
        }
    }
}

fn container(mime_type: String, section: String, parts: Vec<MessagePart>) -> MessagePart {
    MessagePart {
        charset: None,
        content_id: None,
        disposition: None,
        encoding: None,
        filename: String::new(),
        kind: MessagePartKind::Container,
        mime_type,
        parts,
        section,
        size: 0,
    }
}

/// In `multipart/alternative`, the HTML rendition is what Kisa shows and what search indexes (as
/// flattened text), so a plain-text sibling would only cost bandwidth. It is kept in the tree but
/// not fetched.
fn prefer_html(parts: &mut [MessagePart]) {
    let is_body =
        |part: &MessagePart, of: &str| part.kind == MessagePartKind::Body && part.mime_type == of;

    if !parts.iter().any(|part| is_body(part, "text/html")) {
        return;
    }

    for part in parts {
        if is_body(part, "text/plain") {
            part.kind = MessagePartKind::Alternative;
        }
    }
}

fn collect_leaves<'a>(part: &'a MessagePart, leaves: &mut Vec<&'a MessagePart>) {
    if part.kind == MessagePartKind::Container {
        for child in &part.parts {
            collect_leaves(child, leaves);
        }
    } else {
        leaves.push(part);
    }
}

fn normalize_type(mime_type: &str) -> String {
    let normalized = whitespace::trim(mime_type).to_lowercase();

    if normalized.contains('/') {
        normalized
    } else {
        "application/octet-stream".into()
    }
}

fn clean_filename(value: &str, max_length: usize) -> String {
    let visible: String = value
        .chars()
        .filter(|character| !character.is_ascii_control())
        .collect();

    utf16::prefix(whitespace::trim(&visible), max_length).to_owned()
}

fn clean_content_id(value: Option<&str>) -> Option<String> {
    let id = whitespace::trim(value?);
    let id = id.strip_prefix('<').unwrap_or(id);
    let id = id.strip_suffix('>').unwrap_or(id);

    (!id.is_empty()).then(|| id.to_owned())
}

fn to_disposition(value: Option<&str>) -> Option<PartDisposition> {
    let value = whitespace::trim(value?);

    [PartDisposition::Attachment, PartDisposition::Inline]
        .into_iter()
        .find(|disposition| value.eq_ignore_ascii_case(disposition.as_str()))
}
