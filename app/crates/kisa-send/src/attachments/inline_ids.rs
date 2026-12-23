//! Repairs drafts of old versions.

use std::collections::HashSet;
use std::sync::LazyLock;

use kisa_contracts::ContentId;
use kisa_shared::attachment::{MAX_INLINE_IMAGE_BYTES, is_outgoing_inline_image};
use kisa_store::drafts::StoredDraftAttachment;
use regex::Regex;

static IMAGE: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)<img\b([^>]*)>"));
static SOURCE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r#"(?i)\bsrc\s*=\s*(?:"cid:([^"]+)"|'cid:([^']+)')"#));
static ALT: LazyLock<Regex> =
    LazyLock::new(|| pattern(r#"(?i)\balt\s*=\s*(?:"([^"]*)"|'([^']*)')"#));

/// Early versions of scheduled sending lost which attachment was which image of the text. The
/// text still says it, by the image's file name, so each fitting attachment gets its id back, once.
pub fn recover_inline_content_ids(
    body_html: &str,
    mut attachments: Vec<StoredDraftAttachment>,
) -> Vec<StoredDraftAttachment> {
    let mut assigned: HashSet<_> = attachments
        .iter()
        .filter_map(|attachment| attachment.content_id.clone())
        .collect();

    for image in IMAGE.captures_iter(body_html) {
        let attributes = &image[1];
        let content_id = quoted(&SOURCE, attributes).and_then(|id| ContentId::new(id).ok());
        let filename = quoted(&ALT, attributes).map(decode);
        let (Some(content_id), Some(filename)) = (content_id, filename) else {
            continue;
        };

        if assigned.contains(&content_id) {
            continue;
        }

        let missing = attachments.iter_mut().find(|attachment| {
            attachment.content_id.is_none()
                && attachment.filename == filename
                && is_outgoing_inline_image(&attachment.media_type)
                && attachment.size <= MAX_INLINE_IMAGE_BYTES
        });

        if let Some(attachment) = missing {
            attachment.content_id = Some(content_id.clone());
            assigned.insert(content_id);
        }
    }

    attachments
}

/// The attribute's value, in whichever quotes.
fn quoted<'a>(attribute: &Regex, attributes: &'a str) -> Option<&'a str> {
    let found = attribute.captures(attributes)?;

    found.get(1).or(found.get(2)).map(|value| value.as_str())
}

/// Undoes the escaping of the composer, which writes no other entities.
fn decode(value: &str) -> String {
    value
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

#[allow(clippy::expect_used, reason = "the patterns above are fixed")]
fn pattern(source: &str) -> Regex {
    Regex::new(source).expect("the pattern is valid")
}
