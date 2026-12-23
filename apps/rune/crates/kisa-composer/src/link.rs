//! Which addresses a link may have, and which text becomes a link on its own.

use std::sync::LazyLock;

use regex::Regex;

use crate::linkify::{Found, Piece, find, pieces};

/// Hides a scheme when it sits inside one, as in `java\tscript:`, because browsers skip it.
fn is_ignored_in_scheme(c: char) -> bool {
    matches!(c, '\0'..=' ' | '\u{a0}' | '\u{1680}' | '\u{180e}' | '\u{2000}'..='\u{2029}' | '\u{205f}' | '\u{3000}')
}

/// Whether a link may point here: one of the schemes below, or no scheme at all. Everything else,
/// `javascript:` first among them, loses its link.
pub fn is_allowed_href(href: &str) -> bool {
    static ALLOWED: LazyLock<Option<Regex>> = LazyLock::new(|| {
        Regex::new(
            r"(?i)^(?:(?:http|https|ftp|ftps|mailto|tel|callto|sms|cid|xmpp):|[^a-z]|[a-z0-9+.\-]+(?:[^a-z+.\-:]|$))",
        )
        .ok()
    });
    let href: String = href.chars().filter(|&c| !is_ignored_in_scheme(c)).collect();
    href.is_empty()
        || ALLOWED
            .as_ref()
            .is_some_and(|allowed| allowed.is_match(&href))
}

/// Why the address typed into the link editor can't be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkError {
    Empty,
    NotAllowed,
}

impl LinkError {
    pub fn message(self) -> &'static str {
        match self {
            LinkError::Empty => "Enter a link",
            LinkError::NotAllowed => "Enter a valid link",
        }
    }
}

/// The address to store for what was typed into the link editor.
pub fn normalize_href(typed: &str) -> Result<String, LinkError> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Err(LinkError::Empty);
    }
    let href = if scheme_of(typed).is_some() {
        typed.to_owned()
    } else {
        format!("https://{typed}")
    };
    if is_allowed_href(&href) {
        Ok(href)
    } else {
        Err(LinkError::NotAllowed)
    }
}

fn scheme_of(text: &str) -> Option<&str> {
    let (scheme, _) = text.split_once(':')?;
    let mut bytes = scheme.bytes();
    let starts = bytes.next().is_some_and(|b| b.is_ascii_alphabetic());
    (starts && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-')))
        .then_some(scheme)
}

/// Whether text that reads as an address is meant as one. `1.2.3.4` isn't, `http://1.2.3.4` is.
fn is_meant_as_link(text: &str) -> bool {
    if scheme_of(text)
        .is_some_and(|scheme| text[scheme.len() + 1..].starts_with("//") || !text.contains('@'))
    {
        return true;
    }
    let host = text.rsplit('@').next().unwrap_or(text);
    let host = host.split(['/', '?', '#', ':']).next().unwrap_or(host);
    let parts: Vec<&str> = host.split('.').collect();
    let is_number =
        |part: &&str| (1..=3).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit());
    parts.len() > 1 && !(parts.len() == 4 && parts.iter().all(is_number))
}

fn links_itself(found: &Found) -> bool {
    is_allowed_href(&found.text) && is_meant_as_link(&found.text)
}

/// The addresses inside pasted text.
pub(crate) fn links_in(text: &str) -> Vec<Found> {
    find(text).into_iter().filter(links_itself).collect()
}

/// The address a whole text is, for pasting it over a selection.
pub(crate) fn link_from(text: &str) -> Option<String> {
    let found = find(text).into_iter().find(|found| found.text == text)?;
    is_meant_as_link(text).then_some(found.href)
}

/// The link to make of a word once a space or a line break ends it. The whole word has to be the
/// address, alone or in brackets, so `example.com1` and `https://a.com.` stay text.
pub(crate) fn link_of_word(word: &str) -> Option<Found> {
    let mut pieces = pieces(word).into_iter();
    let found = match (pieces.next()?, pieces.next(), pieces.next(), pieces.next()) {
        (Piece::Link(found), None, None, None) => found,
        (Piece::Text(open), Some(Piece::Link(found)), Some(Piece::Text(close)), None)
            if matches!((open.as_str(), close.as_str()), ("(", ")") | ("[", "]")) =>
        {
            found
        }
        _ => return None,
    };
    links_itself(&found).then_some(found)
}

/// The white space that ends a word for the rule above.
pub(crate) fn ends_word(c: char) -> bool {
    is_ignored_in_scheme(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_and_files_are_never_links() {
        for href in [
            "javascript:alert(1)",
            " JaVa\tScRiPt:x",
            "\u{1}javascript:x",
            "data:text/html,x",
            "vbscript:x",
            "file:///x",
        ] {
            assert!(!is_allowed_href(href), "{href:?}");
            assert!(
                normalize_href(href).map_or(true, |href| href.starts_with("https://")),
                "{href:?}"
            );
        }
        for href in [
            "https://a.b/",
            "mailto:a@b.c",
            "tel:+1",
            "cid:x",
            "/path",
            "#part",
            "a.b/c",
            "?q=javascript:x",
        ] {
            assert!(is_allowed_href(href), "{href:?}");
        }
    }

    #[test]
    fn typed_addresses_get_a_scheme() {
        assert_eq!(
            normalize_href(" example.com/a "),
            Ok("https://example.com/a".into())
        );
        assert_eq!(normalize_href("mailto:a@b.c"), Ok("mailto:a@b.c".into()));
        assert_eq!(normalize_href("  "), Err(LinkError::Empty));
    }
}
