//! Finds the quote at the end of a message.
//!
//! A client's own markers come first, and the text patterns only stand in
//! when none is found. A quote is cut only when nothing the sender wrote
//! follows it and something does precede it; otherwise the message is left as
//! it came.

use super::lines::{RenderedLine, is_media};
use super::tree::{NodeId, Tree};
use crate::js_text::is_space;
use crate::quoted_text::find_quoted_text_start;
use crate::quoted_text::headers::{
    MAX_HEADER_LINE_LENGTH, has_forward_separator, is_outlook_from_line, is_quote_header_line,
};

/// Past this many quotes a message is left as it came.
const MAX_MARKERS: usize = 50;

/// Past this much text the patterns are not run; markers still are.
pub(super) const MAX_TEXT_SCAN_LENGTH: usize = 300_000;

/// What a forward's header block might be preceded by in the quote's text.
const FORWARD_PREFIX_LENGTH: usize = 400;

/// Siblings, first to last, that are one quote.
#[derive(Clone, Copy)]
pub(super) struct QuoteRange {
    pub first: NodeId,
    pub last: NodeId,
}

/// Whether a quote is all inside its marker, or runs on after it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Extent {
    Marker,
    ToEnd,
}

/// Which way to look from a node.
#[derive(Clone, Copy)]
enum Side {
    Before,
    After,
}

/// A cut cannot be made among these elements' children.
fn is_structured_parent(tag: &str) -> bool {
    matches!(
        tag,
        "colgroup"
            | "datalist"
            | "dl"
            | "ol"
            | "optgroup"
            | "select"
            | "table"
            | "tbody"
            | "tfoot"
            | "thead"
            | "tr"
            | "ul"
    )
}

/// A quote is not lifted out of the cell or item it sits in.
fn is_containing(tag: &str) -> bool {
    matches!(tag, "body" | "dd" | "li" | "td" | "th")
}

impl Tree {
    fn beside(&self, id: NodeId, side: Side) -> Option<NodeId> {
        match side {
            Side::Before => self.node(id).previous,
            Side::After => self.node(id).next,
        }
    }

    fn siblings_show_content(&self, id: NodeId, side: Side) -> bool {
        std::iter::successors(self.beside(id, side), |node| self.beside(*node, side))
            .any(|node| self.has_visible_content(node))
    }

    /// Whether anything visible sits beside a node, at its level or any above.
    fn has_content_beside(&self, id: NodeId, root: NodeId, side: Side) -> bool {
        std::iter::successors(Some(id), |node| self.node(*node).parent)
            .take_while(|node| *node != root)
            .any(|node| self.siblings_show_content(node, side))
    }

    pub(super) fn is_attribution_text(&self, id: NodeId) -> bool {
        // An attribution sits in a short element of its own.
        self.short_text(id, MAX_HEADER_LINE_LENGTH)
            .is_some_and(|text| is_quote_header_line(&text))
    }

    /// Whether a sibling just above a quote belongs to it: its attribution, a
    /// rule, an empty spacer, or Outlook's marker for where the reply ended.
    fn belongs_above(&self, id: NodeId) -> bool {
        let Some(tag) = self.tag(id) else {
            return !self.has_visible_content(id) || self.is_attribution_text(id);
        };

        if matches!(tag, "br" | "hr") || self.is_quote_start(id) || self.is_cite_prefix(id) {
            return true;
        }

        if self.has_visible_content(id) {
            self.is_attribution_text(id)
        } else {
            !is_media(tag)
        }
    }

    fn last_sibling(&self, id: NodeId) -> NodeId {
        self.node(id)
            .parent
            .and_then(|parent| self.node(parent).last_child)
            .unwrap_or(id)
    }

    /// Widens a quote over the attribution above it, then out of wrappers
    /// that hold nothing else, so the cut takes the whole of it.
    fn widen(&self, mut range: QuoteRange, extent: Extent, root: NodeId) -> QuoteRange {
        loop {
            while let Some(previous) = self
                .node(range.first)
                .previous
                .filter(|previous| self.belongs_above(*previous))
            {
                range.first = previous;
            }

            let Some(parent) = self.parent_element(range.first).filter(|parent| {
                *parent != root
                    && !self.tag(*parent).is_some_and(is_containing)
                    && !self.siblings_show_content(range.first, Side::Before)
                    && !self.siblings_show_content(range.last, Side::After)
            }) else {
                return range;
            };

            // A quote that opens with a header runs to the end, so out of a
            // wrapper it takes in everything after the wrapper too: Outlook
            // for Windows puts the original after the wrapper round its
            // header block.
            range = QuoteRange {
                first: parent,
                last: match extent {
                    Extent::Marker => parent,
                    Extent::ToEnd => self.last_sibling(parent),
                },
            };
        }
    }

    /// Whether a quote wrapper holds text of the reply's own beside its
    /// quotes.
    fn holds_reply_text(&self, wrapper: NodeId) -> bool {
        self.is_quote_wrapper(wrapper)
            && self.children(wrapper).any(|child| {
                self.has_visible_content(child)
                    && !self.is_attribution_text(child)
                    && !self.is_tag(child, "blockquote")
                    && !self.is_attribution(child)
            })
    }

    /// All the text in a root before a node, on one line.
    fn text_before(&self, root: NodeId, end: NodeId) -> String {
        self.descendants(root)
            .take_while(|node| *node != end)
            .filter_map(|node| self.text(node))
            .collect()
    }

    /// The first of the text in a range, on one line.
    fn opening_text(&self, range: QuoteRange, length: usize) -> String {
        let mut opening = String::new();
        let mut left = length;

        let nodes = std::iter::successors(Some(range.first), |node| {
            (*node != range.last)
                .then(|| self.node(*node).next)
                .flatten()
        });

        let characters = nodes
            .flat_map(|node| std::iter::once(node).chain(self.descendants(node)))
            .filter_map(|node| self.text(node))
            .flat_map(str::chars)
            .skip_while(|c| is_space(*c));

        for c in characters {
            if c.len_utf16() > left {
                break;
            }

            left -= c.len_utf16();
            opening.push(c);
        }

        opening
    }

    /// A quote range that can be cut where it is, if any.
    fn cuttable_range(&self, start: NodeId, extent: Extent, root: NodeId) -> Option<QuoteRange> {
        if extent == Extent::Marker && self.holds_reply_text(start) {
            return None;
        }

        let range = self.widen(
            QuoteRange {
                first: start,
                last: match extent {
                    Extent::Marker => start,
                    Extent::ToEnd => self.last_sibling(start),
                },
            },
            extent,
            root,
        );

        let parent = self.parent_element(range.first)?;

        if self.tag(parent).is_some_and(is_structured_parent)
            || self.has_content_beside(range.last, root, Side::After)
            || !self.has_content_beside(range.first, root, Side::Before)
        {
            return None;
        }

        // Neither what the sender wrote above the quote nor the quote's
        // opening may be a forward's header: a forwarded message is the point
        // of the message, not history.
        let is_forward = has_forward_separator(&self.opening_text(range, FORWARD_PREFIX_LENGTH))
            || has_forward_separator(&self.text_before(root, range.first));

        (!is_forward).then_some(range)
    }

    /// Whether the nearest marker round an element is inside a root, so the
    /// element is part of another quote.
    fn is_inside_marker(&self, id: NodeId, root: NodeId) -> bool {
        std::iter::successors(self.parent_element(id), |node| self.parent_element(*node))
            .take_while(|node| *node != root)
            .any(|node| self.is_quote_marker(node))
    }

    fn marker_range(&self, root: NodeId) -> Option<QuoteRange> {
        let markers = self
            .descendants(root)
            .filter(|node| self.is_quote_marker(*node) && !self.is_inside_marker(*node, root));

        for (tried, marker) in markers.enumerate() {
            if tried == MAX_MARKERS {
                return None;
            }

            let extent = if self.is_quote_container(marker) {
                Extent::Marker
            } else {
                Extent::ToEnd
            };

            if let Some(range) = self.cuttable_range(marker, extent, root) {
                return Some(range);
            }
        }

        self.descendants(root)
            .filter(|node| {
                self.has_outlook_border(*node)
                    && self
                        .first_rendered_lines(*node, 1)
                        .first()
                        .is_some_and(|line| is_outlook_from_line(&line.text))
                    && !self.is_inside_marker(*node, root)
            })
            .take(MAX_MARKERS)
            .find_map(|border| self.cuttable_range(border, Extent::ToEnd, root))
    }

    /// The node a line begins with among its block's children, so everything
    /// from it on can be cut. Nothing when the line begins inside an element
    /// that also holds what came before it.
    fn start_of_line(&mut self, line: &RenderedLine) -> Option<NodeId> {
        let mut node = if line.offset > 0 {
            self.split_text(line.node, line.offset)
        } else {
            line.node
        };

        while self.node(node).parent != Some(line.block) {
            if self.siblings_show_content(node, Side::Before) {
                return None;
            }

            node = self.parent_element(node)?;
        }

        Some(node)
    }

    fn is_in_blockquote(&self, line: &RenderedLine, root: NodeId) -> bool {
        std::iter::successors(Some(line.block), |node| self.parent_element(*node))
            .take_while(|node| *node != root)
            .any(|node| self.is_tag(node, "blockquote"))
    }

    /// Whether the lines under a header read as one quote. Where they include
    /// blockquotes, text after one is the reply answering between or under
    /// them, which the patterns cannot see: they only know `>`.
    fn is_unbroken_quote(&self, lines: &[RenderedLine], root: NodeId) -> bool {
        lines
            .iter()
            .map(|line| self.is_in_blockquote(line, root))
            .skip_while(|is_quoted| !is_quoted)
            .all(|is_quoted| is_quoted)
    }

    /// A trailing quote that only its text gives away, as the patterns read it.
    fn text_range(&mut self, root: NodeId) -> Option<QuoteRange> {
        if self.is_text_longer_than(root, MAX_TEXT_SCAN_LENGTH) {
            return None;
        }

        let lines = self.rendered_lines(root);
        let texts: Vec<&str> = lines.iter().map(|line| line.text.as_str()).collect();
        let index = find_quoted_text_start(&texts)?;

        if !self.is_unbroken_quote(&lines[index + 1..], root) {
            return None;
        }

        let start = self.start_of_line(&lines[index])?;

        self.cuttable_range(start, Extent::ToEnd, root)
    }

    pub(super) fn find_quote_range(&mut self, root: NodeId) -> Option<QuoteRange> {
        self.marker_range(root).or_else(|| self.text_range(root))
    }
}
