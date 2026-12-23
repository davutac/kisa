//! Renaming the elements that act while a message is still being parsed.

use std::borrow::Cow;

const ACTIVE_TAGS: [&[u8]; 3] = [b"iframe", b"link", b"meta"];
const INERT_TAG: &str = "<param";

/// The length of `<iframe`, `<link` or `<meta` at the start of some markup,
/// when the parser would create that element from it: the name, in any ASCII
/// case, must be followed by white space, `/` or `>`.
fn active_start_tag_len(markup: &[u8]) -> Option<usize> {
    let name = markup.get(1..)?;

    ACTIVE_TAGS.iter().find_map(|tag| {
        let matches = name
            .get(..tag.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(tag))
            && matches!(
                name.get(tag.len()),
                Some(b'\t' | b'\n' | 0x0c | b'\r' | b' ' | b'/' | b'>')
            );

        matches.then_some(tag.len() + 1)
    })
}

/// Turns every `<link>`, `<meta>` and `<iframe>` in a message into an inert
/// `<param>`. Each of them acts while the message is parsed, which is before
/// anything can be done to the loaded document, and in a way the document's
/// policy does not govern:
///
/// - `<link rel="preconnect">` opens a connection to the named host, and
///   `dns-prefetch` resolves it, which tells the sender when the message was
///   opened. WebKit makes that connection whatever the policy says.
/// - `<iframe>` is a second document this crate never sees. Its markup
///   arrives entity-encoded inside an attribute, so a `<link>` in it is not
///   found here, and its links are never prepared.
/// - `<meta name="referrer">` replaces the document's `no-referrer`, since the
///   last one wins, and `<meta http-equiv="refresh">` navigates.
///
/// The tag is renamed, not removed: removing text can join what is left into a
/// new tag (`<<meta>link …>`), and a rename cannot. `<param>` is a void
/// element, so no following content is swallowed, and it does nothing outside
/// an `<object>`, which the policy keeps from loading. What stood inside an
/// `<iframe>` becomes part of the message, under the same rules as the rest.
#[must_use]
pub fn neutralize_active_elements(html: &str) -> Cow<'_, str> {
    let bytes = html.as_bytes();
    let mut result = String::new();
    let mut copied = 0;

    for (at, _) in html.match_indices('<') {
        // A tag's length ends on an ASCII letter, so both cuts are on
        // character boundaries.
        if let Some(length) = active_start_tag_len(&bytes[at..]) {
            result.push_str(&html[copied..at]);
            result.push_str(INERT_TAG);
            copied = at + length;
        }
    }

    if copied == 0 {
        return Cow::Borrowed(html);
    }

    result.push_str(&html[copied..]);
    Cow::Owned(result)
}
