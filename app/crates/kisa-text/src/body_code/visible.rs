//! What a reader sees of a message, and whether its layout singles a number out.

use std::sync::LazyLock;

use html5ever::tendril::TendrilSink;
use html5ever::{Attribute, ParseOpts, local_name, ns, parse_fragment};
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use regex::Regex;

use super::MAX_CODE_TEXT;
use super::select::select_number;
use crate::pattern::{compile, space, word};
use crate::utf16;
use crate::whitespace::{is_space, trim};

const MAX_MARKUP_TAGS: usize = 600;
const MAX_DEPTH: usize = 48;

pub(super) struct VisibleBody {
    pub text: String,
    /// The number has formatting that only a code gets.
    pub emphasized: bool,
}

/// `None` when the visible text leads to another number than `digits`, or to none.
///
/// The search rendition in `text` also includes quoted and hidden text, so a message with HTML is
/// read again from its parsed markup.
pub(super) fn visible_body(text: &str, digits: &str, html: Option<&str>) -> Option<VisibleBody> {
    let Some(html) = html else {
        return (!QUOTE_OR_RULE.is_match(text)).then(|| VisibleBody {
            text: text.to_owned(),
            emphasized: false,
        });
    };

    if html.bytes().filter(|byte| *byte == b'<').count() > MAX_MARKUP_TAGS {
        return None;
    }

    let mut reader = Reader {
        digits,
        parts: Vec::new(),
        emphasized: false,
    };
    reader.visit(&parse(html).document, 0);
    let text = trim(&collapse_spaces(&reader.parts.join(" "))).to_owned();

    if utf16::is_longer_than(&text, MAX_CODE_TEXT) || select_number(&text)?.as_str() != digits {
        return None;
    }

    Some(VisibleBody {
        text,
        emphasized: reader.emphasized,
    })
}

/// A quoted line, or the rule mail clients put above an earlier message. A line starts wherever
/// JavaScript's `m` flag says so.
static QUOTE_OR_RULE: LazyLock<Regex> = LazyLock::new(|| {
    compile(concat!(
        r"(?:^|[\n\r\x{2028}\x{2029}])(?:[",
        space!(),
        "]*>|---)"
    ))
});

/// Parses markup inside a `<template>`, where cells and rows need no table around them.
fn parse(html: &str) -> RcDom {
    let context = html5ever::QualName::new(None, ns!(html), local_name!("template"));

    parse_fragment(
        RcDom::default(),
        ParseOpts::default(),
        context,
        Vec::new(),
        true,
    )
    .one(html)
}

struct Reader<'a> {
    digits: &'a str,
    parts: Vec<String>,
    emphasized: bool,
}

impl Reader<'_> {
    /// Keeps visual line breaks distinct from whitespace in the HTML source.
    fn visit(&mut self, node: &Handle, depth: usize) {
        // The fragment's nodes sit below the document and a root element, which are not markup.
        if depth > MAX_DEPTH + 1 {
            return;
        }

        for child in node.children.borrow().iter() {
            match &child.data {
                NodeData::Text { contents } => {
                    self.parts.push(collapse_runs(&contents.borrow(), is_space));
                }
                NodeData::Element { name, attrs, .. } => {
                    let attributes = attrs.borrow();

                    if is_hidden_or_quoted(&name.local, &attributes) {
                        continue;
                    }

                    let is_block = matches!(
                        &*name.local,
                        "br" | "div" | "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "pre"
                    );

                    if is_block {
                        self.parts.push("\n".to_owned());
                    }

                    let start = self.parts.len();
                    self.visit(child, depth + 1);

                    if emphasizes_code(&name.local, &attributes)
                        && trim(&self.parts[start..].concat()) == self.digits
                    {
                        self.emphasized = true;
                    }

                    if is_block {
                        self.parts.push("\n".to_owned());
                    }
                }
                _ => {}
            }
        }
    }
}

fn is_hidden_or_quoted(tag: &str, attributes: &[Attribute]) -> bool {
    static QUOTE: LazyLock<Regex> = LazyLock::new(|| {
        compile("(?i)gmail_quote|yahoo_quoted|protonmail_quote|divRplyFwdMsg|moz-cite")
    });
    static HIDING_STYLE: LazyLock<Regex> = LazyLock::new(|| {
        compile(concat!(
            "(?i)display[",
            space!(),
            "]*:[",
            space!(),
            "]*none|visibility[",
            space!(),
            "]*:[",
            space!(),
            "]*hidden|(?:opacity|font-size|max-height)[",
            space!(),
            "]*:[",
            space!(),
            "]*0(?:px)?(?:[",
            space!(),
            ";!]|$)"
        ))
    });

    matches!(
        tag,
        "a" | "blockquote"
            | "del"
            | "head"
            | "script"
            | "style"
            | "template"
            | "noscript"
            | "title"
            | "svg"
            | "footer"
    ) || attributes
        .iter()
        .any(|attribute| match &*attribute.name.local {
            "hidden" => true,
            "aria-hidden" => &*attribute.value == "true",
            "id" | "class" => QUOTE.is_match(&attribute.value),
            "style" => HIDING_STYLE.is_match(&attribute.value),
            _ => false,
        })
}

/// Headings often contain order numbers. This requires more specific formatting before treating
/// the presentation alone as evidence.
fn emphasizes_code(tag: &str, attributes: &[Attribute]) -> bool {
    static WIDE_LETTER_SPACING: LazyLock<Regex> = LazyLock::new(|| {
        compile(concat!(
            "(?i)(?:^|;)[",
            space!(),
            "]*letter-spacing[",
            space!(),
            "]*:[",
            space!(),
            r"]*(?:[1-9][0-9]*(?:\.[0-9]+)?px|(?:0?\.[1-9][0-9]*|[1-9][0-9]*)r?em)(?:[^",
            word!(),
            "]|$)"
        ))
    });

    tag == "code"
        || attributes.iter().any(|attribute| {
            &*attribute.name.local == "style" && WIDE_LETTER_SPACING.is_match(&attribute.value)
        })
}

fn collapse_spaces(text: &str) -> String {
    collapse_runs(text, |character| character == ' ')
}

/// Makes one space of every run of matching characters, at the ends too.
fn collapse_runs(text: &str, matches: impl Fn(char) -> bool) -> String {
    let mut collapsed = String::with_capacity(text.len());
    let mut in_run = false;

    for character in text.chars() {
        let is_match = matches(character);

        if !is_match {
            collapsed.push(character);
        } else if !in_run {
            collapsed.push(' ');
        }

        in_run = is_match;
    }

    collapsed
}
