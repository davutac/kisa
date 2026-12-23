//! Inline images travel inside the message as attachments, and the body
//! points at them with `cid:` urls. Nothing in a web view resolves that
//! scheme, so the bytes are put into the body as data urls. Unlike remote
//! images this costs the reader nothing in privacy: the parts are already part
//! of the message, so displaying them tells the sender nothing.
//!
//! Until an image is there, its `cid:` reference stays, and the document keeps
//! its space without a broken-image icon. `fill_images_call` puts images that
//! arrive later into a document that is already on screen.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use regex::{Captures, Regex};

use crate::js_text::{js_space, trim};
use crate::pattern;

pub const MAX_INLINE_IMAGE_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_INLINE_MESSAGE_BYTES: u64 = 8 * 1024 * 1024;

static CID_URL: LazyLock<Regex> =
    LazyLock::new(|| pattern(concat!(r#"(?i)cid:([^"')>"#, js_space!(), "]+)")));

/// Whether a part's media type can be shown as an image data url. It is
/// written into the markup, so nothing that could end an attribute passes.
#[must_use]
pub fn is_inline_image_media_type(media_type: &str) -> bool {
    media_type
        .get(..6)
        .is_some_and(|kind| kind.eq_ignore_ascii_case("image/"))
        && media_type.len() > 6
        && media_type[6..]
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.+-".contains(&byte))
}

/// Percent-decoding as `decodeURIComponent` does it: text with a broken
/// escape, or bytes that are not UTF-8, is not decoded at all.
fn percent_decode(text: &str) -> Option<String> {
    let mut decoded = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();

    while let Some(byte) = bytes.next() {
        decoded.push(if byte == b'%' {
            let mut digit = || char::from(bytes.next()?).to_digit(16);
            let (high, low) = (digit()?, digit()?);

            u8::try_from(high * 16 + low).ok()?
        } else {
            byte
        });
    }

    String::from_utf8(decoded).ok()
}

/// Senders write the same content id in different spellings, and the body may
/// percent-encode it, so both sides are folded before they are compared.
#[must_use]
pub fn normalize_content_id(content_id: &str) -> String {
    let trimmed = trim(content_id);
    let trimmed = trimmed.strip_prefix('<').unwrap_or(trimmed);
    let trimmed = trimmed.strip_suffix('>').unwrap_or(trimmed);

    percent_decode(trimmed)
        .as_deref()
        .unwrap_or(trimmed)
        .to_lowercase()
}

/// The content ids a body points at, normalized.
#[must_use]
pub fn collect_referenced_content_ids(html: &str) -> HashSet<String> {
    CID_URL
        .captures_iter(html)
        .map(|reference| normalize_content_id(&reference[1]))
        .collect()
}

/// What picking a body's images needs to know about an attachment.
pub struct InlineImageCandidate<'a> {
    pub content_id: Option<&'a str>,
    pub media_type: &'a str,
    pub size: u64,
}

/// Picks the attachments worth fetching for a body, by index: images the body
/// actually points at, small enough to travel as text, until the message
/// budget runs out.
#[must_use]
pub fn select_inline_images(html: &str, attachments: &[InlineImageCandidate<'_>]) -> Vec<usize> {
    let mut wanted = collect_referenced_content_ids(html);
    let mut budget = MAX_INLINE_MESSAGE_BYTES;
    let mut selected = Vec::new();

    for (index, attachment) in attachments.iter().enumerate() {
        let Some(content_id) = attachment
            .content_id
            .filter(|content_id| !trim(content_id).is_empty())
        else {
            continue;
        };

        // Taken out once picked, so a second part with the same id is not.
        if is_inline_image_media_type(attachment.media_type)
            && attachment.size <= MAX_INLINE_IMAGE_BYTES
            && attachment.size <= budget
            && wanted.remove(&normalize_content_id(content_id))
        {
            budget -= attachment.size;
            selected.push(index);
        }
    }

    selected
}

#[must_use]
pub fn to_image_data_url(media_type: &str, bytes: &[u8]) -> Option<String> {
    is_inline_image_media_type(media_type)
        .then(|| format!("data:{media_type};base64,{}", STANDARD.encode(bytes)))
}

/// Points the body at the images that were fetched, given by normalized
/// content id. References that were not fetched keep their `cid:` url, which
/// stays as dead as it was before.
#[must_use]
pub fn fill_inline_images<'a>(html: &'a str, data_urls: &HashMap<String, String>) -> Cow<'a, str> {
    if data_urls.is_empty() {
        return Cow::Borrowed(html);
    }

    CID_URL.replace_all(html, |reference: &Captures<'_>| {
        data_urls
            .get(&normalize_content_id(&reference[1]))
            .cloned()
            .unwrap_or_else(|| reference[0].to_owned())
    })
}
