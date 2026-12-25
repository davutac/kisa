//! The markup clients put round a quote. Each writes its own; see
//! docs/research/2026-11-27-quoted-replies.md.

use std::sync::LazyLock;

use html5ever::tree_builder::QuirksMode;
use regex::Regex;

use super::tree::{NodeId, Tree};
use crate::js_text::js_space;
use crate::pattern;

/// Outlook for Windows draws a rule over its header block as a border.
static BORDER_TOP: LazyLock<Regex> = LazyLock::new(|| pattern("(?i)border-top: ?solid"));

static KEEPS_WHITE_SPACE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        "(?i)white-space[",
        js_space!(),
        "]*:[",
        js_space!(),
        "]*pre"
    ))
});

impl Tree {
    /// Whether two names in a selector and a document are the same one.
    fn is_same_name(&self, one: &str, other: &str) -> bool {
        if self.quirks_mode == QuirksMode::Quirks {
            one.eq_ignore_ascii_case(other)
        } else {
            one == other
        }
    }

    fn has_class(&self, id: NodeId, classes: &[&str]) -> bool {
        self.attribute(id, "class").is_some_and(|value| {
            value
                .split_ascii_whitespace()
                .any(|class| classes.iter().any(|name| self.is_same_name(class, name)))
        })
    }

    /// A marker that holds a whole quote: nothing may follow it.
    pub fn is_quote_container(&self, id: NodeId) -> bool {
        self.has_class(
            id,
            &[
                "gmail_quote",
                "yahoo_quoted",
                "protonmail_quote",
                "zmail_extra",
                "tutanota_quote",
            ],
        ) || (self.is_tag(id, "blockquote")
            && (self.has_class(id, &["iosymail"])
                || self
                    .attribute(id, "type")
                    .is_some_and(|kind| kind.eq_ignore_ascii_case("cite"))))
            || self.attribute(id, "id").is_some_and(|value| {
                value.contains("yahoo_quoted")
                    || value.ends_with("mail-editor-reference-message-container")
                    || self.is_same_name(value, "OLK_SRC_BODY_SECTION")
            })
    }

    /// A marker that opens a quote whose original follows as its siblings:
    /// Outlook's header block and its marker for where the reply ended.
    /// Exchange prefixes ids it rewrites with `x_`, so ids match by suffix.
    pub fn is_quote_start(&self, id: NodeId) -> bool {
        self.attribute(id, "id").is_some_and(|value| {
            value.ends_with("appendonsend") || value.ends_with("divRplyFwdMsg")
        })
    }

    pub fn is_quote_marker(&self, id: NodeId) -> bool {
        self.is_quote_container(id) || self.is_quote_start(id)
    }

    /// Any element that some client puts round a quote or its header. Exchange prefixes the names it
    /// rewrites, so a part of one is enough.
    pub fn looks_quoted(&self, id: NodeId) -> bool {
        self.is_tag(id, "blockquote")
            || self.is_quote_marker(id)
            || ["class", "id"].iter().any(|name| {
                self.attribute(id, name).is_some_and(|value| {
                    let value = value.to_ascii_lowercase();

                    ["quote", "moz-cite", "gmail_attr", "forward"]
                        .iter()
                        .any(|part| value.contains(part))
                })
            })
    }

    /// Thunderbird's attribution. It opens no quote by itself: under it the
    /// quote is a blockquote, and the reply may follow that.
    pub fn is_cite_prefix(&self, id: NodeId) -> bool {
        self.has_class(id, &["moz-cite-prefix"])
    }

    pub fn is_attribution(&self, id: NodeId) -> bool {
        self.has_class(id, &["gmail_attr"])
    }

    /// A wrapper that holds an attribution and blockquotes. Someone answering
    /// between quoted paragraphs in Gmail splits its blockquote and writes
    /// inside the wrapper, between the halves.
    pub fn is_quote_wrapper(&self, id: NodeId) -> bool {
        self.is_tag(id, "div") && self.has_class(id, &["gmail_quote", "protonmail_quote"])
    }

    pub fn has_outlook_border(&self, id: NodeId) -> bool {
        self.is_tag(id, "div")
            && self
                .attribute(id, "style")
                .is_some_and(|style| BORDER_TOP.is_match(style))
    }

    /// Whether an element shows its text's own line breaks, as `<pre>` does.
    pub fn keeps_white_space(&self, id: NodeId) -> bool {
        self.is_tag(id, "pre")
            || self
                .attribute(id, "style")
                .is_some_and(|style| KEEPS_WHITE_SPACE.is_match(style))
    }
}
