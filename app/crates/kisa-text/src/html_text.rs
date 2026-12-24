//! Flattens a message's HTML into the plain text the search index stores.
//!
//! This is deliberately a pattern pass rather than a DOM parse: it runs once per message across an
//! entire mailbox. Code detection confirms candidates against parsed markup separately.
//!
//! The HTML is sender-controlled, so every step has to stay linear in its length.

use std::sync::LazyLock;

use regex::Regex;

use crate::entities::decode_html_entities;
use crate::pattern::{compile, space, word};
use crate::whitespace;

pub fn to_index_text(html: &str) -> String {
    let mut text = within_markup(html, remove_raw_text_elements);
    text = within_markup(&text, remove_comments);
    // Block-level tags become spaces before the other tags are dropped, so `<p>one</p><p>two</p>`
    // indexes as two words rather than one token.
    text = within_markup(&text, |markup| {
        BLOCK_BOUNDARY.replace_all(markup, " ").into_owned()
    });
    text = within_markup(&text, |markup| TAG.replace_all(markup, "").into_owned());

    whitespace::collapse(&decode_html_entities(&text))
}

static BLOCK_BOUNDARY: LazyLock<Regex> = LazyLock::new(|| {
    compile(concat!(
        "(?i)</?(?:br|div|li|p|tr|h[1-6])(?:[^>",
        word!(),
        "][^>]*)?>"
    ))
});

static TAG: LazyLock<Regex> = LazyLock::new(|| compile("<[^>]*>"));

/// Applies a markup step to the text up to its last `>`. Everything a step removes ends with one,
/// so the rest is plain text, and leaving it out keeps each `<` in it from being read to the end of
/// the message once more.
fn within_markup(text: &str, step: impl FnOnce(&str) -> String) -> String {
    let markup_end = text.rfind('>').map_or(0, |last| last + 1);
    let mut stepped = step(&text[..markup_end]);
    stepped.push_str(&text[markup_end..]);

    stepped
}

/// Replaces each `<script>` and `<style>` element, content included, with a space.
///
/// A missing closing tag is remembered, since every later opening of the same element is unclosed
/// too; looking for it again each time would reread the rest of the message.
fn remove_raw_text_elements(markup: &str) -> String {
    static OPENING: LazyLock<Regex> =
        LazyLock::new(|| compile(concat!("(?i)<(script|style)(?:[^>", word!(), "][^>]*)?>")));
    static SCRIPT_END: LazyLock<Regex> =
        LazyLock::new(|| compile(concat!("(?i)</script[", space!(), "]*>")));
    static STYLE_END: LazyLock<Regex> =
        LazyLock::new(|| compile(concat!("(?i)</style[", space!(), "]*>")));

    let mut elements = [
        ("script", &*SCRIPT_END, false),
        ("style", &*STYLE_END, false),
    ];
    let mut text = String::with_capacity(markup.len());
    let mut copied_until = 0;
    let mut position = 0;

    while let Some(opening) = OPENING.captures_at(markup, position) {
        let tag = opening.get_match();
        position = tag.end();

        // The pattern also takes a long s for an `s`, which is no element.
        let Some((_, closing, unclosed)) = elements
            .iter_mut()
            .find(|(name, ..)| opening[1].eq_ignore_ascii_case(name))
        else {
            continue;
        };

        if *unclosed {
            continue;
        }

        let Some(end) = closing.find_at(markup, position) else {
            *unclosed = true;
            continue;
        };

        text.push_str(&markup[copied_until..tag.start()]);
        text.push(' ');
        copied_until = end.end();
        position = end.end();
    }

    text.push_str(&markup[copied_until..]);

    text
}

/// Replaces each `<!-- … -->` comment with a space, in one forward pass.
fn remove_comments(markup: &str) -> String {
    let mut text = String::with_capacity(markup.len());
    let mut rest = markup;

    while let Some((before, comment)) = rest.split_once("<!--") {
        // No later comment can close either, so the rest is kept as written.
        let Some((_, after)) = comment.split_once("-->") else {
            break;
        };

        text.push_str(before);
        text.push(' ');
        rest = after;
    }

    text.push_str(rest);

    text
}
