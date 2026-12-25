//! Splits the earlier messages quoted at the end of an HTML message off it,
//! one message per level of quoting, so the conversation can show each by
//! itself.
//!
//! The message is parsed into a tree that runs nothing and loads nothing, so
//! reading a hostile message here tells its sender nothing. What is cut from
//! it is HTML again, and is shown only through `MessageDocument`, like any
//! message.

mod lines;
mod markers;
mod parse;
mod range;
mod serialize;
mod tree;
mod unquote;

use crate::active_elements::neutralize_active_elements;
use crate::js_text::is_longer_than;
use crate::quoted_text::MAX_QUOTE_DEPTH;
use crate::quoted_text::sender::{QUOTE_HEADER_LINES, QuoteSender, parse_quote_sender};
use tree::{NodeId, Tree};

/// A longer message is shown whole rather than read twice.
const MAX_HTML_LENGTH: usize = 1_000_000;

#[derive(Clone, PartialEq, Eq)]
pub struct QuotedHtmlMessage {
    /// What the quoted message said, without its header or quote look.
    pub html: String,
    pub sender: QuoteSender,
}

/// An HTML message and the chain of messages quoted at its end.
#[derive(Clone, PartialEq, Eq)]
pub struct SplitQuotedHtml {
    /// The message without the quotes at its end.
    pub html: String,
    /// Each earlier message it quotes, nearest first.
    pub quotes: Vec<QuotedHtmlMessage>,
    /// The whole message as text, quotes included, one line per line.
    pub text: String,
}

impl std::fmt::Debug for QuotedHtmlMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QuotedHtmlMessage")
            .field("sender", &self.sender)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for SplitQuotedHtml {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SplitQuotedHtml")
            .field("quotes", &self.quotes)
            .finish_non_exhaustive()
    }
}

/// The elements every document has, however little was written of it.
struct Page {
    html: NodeId,
    head: NodeId,
    /// The body, or the frame set that takes its place.
    body: NodeId,
}

impl Page {
    fn of(tree: &Tree) -> Option<Self> {
        let html = tree
            .children(Tree::DOCUMENT)
            .find(|child| tree.is_tag(*child, "html"))?;

        let part = |tags: &[&str]| {
            tree.children(html)
                .find(|child| tree.tag(*child).is_some_and(|tag| tags.contains(&tag)))
        };

        Some(Self {
            html,
            head: part(&["head"])?,
            body: part(&["body", "frameset"])?,
        })
    }
}

/// Takes every style out of a document and returns them as HTML, in order.
fn take_styles(tree: &mut Tree) -> String {
    let styles: Vec<NodeId> = tree
        .descendants(Tree::DOCUMENT)
        .filter(|node| tree.is_tag(*node, "style"))
        .collect();

    styles
        .into_iter()
        .map(|style| {
            tree.detach(style);
            tree.outer_html(style)
        })
        .collect()
}

/// What an HTML message says, one line per line it shows, for where no page can show it. Nothing for
/// one too long or too deep to be parsed here.
#[must_use]
pub fn rendered_text(html: &str) -> Option<String> {
    if is_longer_than(html, MAX_HTML_LENGTH) {
        return None;
    }

    let tree = parse::parse_document(html)?;
    let page = Page::of(&tree)?;

    Some(text_of(&tree, page.body))
}

/// Whether any part of an HTML message may be a quote: by its markup, or by what its lines say. Also
/// yes for one that cannot be read.
pub(crate) fn has_signs_of_quote(html: &str) -> bool {
    if is_longer_than(html, MAX_HTML_LENGTH) {
        return true;
    }

    let Some(tree) = parse::parse_document(html) else {
        return true;
    };
    let Some(page) = Page::of(&tree) else {
        return true;
    };

    // Gmail leaves the wrapper of a quote behind when the quote is taken out.
    tree.descendants(page.body)
        .any(|node| tree.looks_quoted(node) && !tree.first_rendered_lines(node, 1).is_empty())
        || crate::quoted_text::has_signs_of_quote(&text_of(&tree, page.body))
}

fn text_of(tree: &Tree, body: NodeId) -> String {
    let lines = tree.rendered_lines(body).into_iter();

    lines.map(|line| line.text).collect::<Vec<_>>().join("\n")
}

/// An HTML message and the chain of messages quoted at its end, or nothing
/// when it has none to set apart. Each part keeps the message's styles and
/// its `<html>` and `<body>` attributes, which the parser of the document it
/// is shown in applies again.
#[must_use]
pub fn split_quoted_html(html: &str) -> Option<SplitQuotedHtml> {
    if is_longer_than(html, MAX_HTML_LENGTH) {
        return None;
    }

    let mut tree = parse::parse_document(&neutralize_active_elements(html))?;

    // The message's styles go to every part. They are taken out of the body
    // as well as the head: renaming a `<meta>` ends the head early, so the
    // styles after it are parsed into the body. They leave before the quote is
    // looked for, so none of them can be the node a quote is cut from.
    let styles = take_styles(&mut tree);
    let page = Page::of(&tree)?;
    let first = tree.find_quote_range(page.body)?;

    let text = text_of(&tree, page.body);

    let shell = [
        tree.start_tag(page.html),
        tree.inner_html(page.head),
        styles,
        tree.start_tag(page.body),
    ]
    .concat();

    let mut quotes = Vec::new();
    let mut next = Some(tree.cut(first));

    for depth in 1..=MAX_QUOTE_DEPTH {
        let Some(quote) = next else {
            break;
        };

        let header: Vec<String> = tree
            .first_rendered_lines(quote, QUOTE_HEADER_LINES)
            .into_iter()
            .map(|line| line.text)
            .collect();

        let content = tree.unquote(quote);
        tree.remove_quote_marks(content);

        next = (depth < MAX_QUOTE_DEPTH)
            .then(|| tree.find_quote_range(content))
            .flatten()
            .map(|older| tree.cut(older));

        // A quote of a message that said nothing is not worth a chip.
        if tree.has_visible_content(quote) {
            quotes.push(QuotedHtmlMessage {
                html: format!("{shell}{}", tree.inner_html(quote)),
                sender: parse_quote_sender(&header),
            });
        }
    }

    Some(SplitQuotedHtml {
        html: format!("{shell}{}", tree.inner_html(page.body)),
        quotes,
        text,
    })
}
