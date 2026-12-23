//! What a message shows, worked out from its tags. The document is never laid
//! out, so this is the only way to its lines, and it gives the same answer at
//! any width.

use super::tree::{NodeData, NodeId, Tree};
use crate::js_text::{is_blank, is_space, push_collapsed, trim};

/// Elements whose text is never shown.
fn is_silent(tag: &str) -> bool {
    matches!(
        tag,
        "head" | "link" | "meta" | "noscript" | "script" | "style" | "template" | "title"
    )
}

pub(super) fn is_media(tag: &str) -> bool {
    matches!(
        tag,
        "canvas" | "embed" | "img" | "object" | "picture" | "svg" | "video"
    )
}

/// Elements that begin and end a line of text.
fn is_block(tag: &str) -> bool {
    matches!(
        tag,
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "body"
            | "center"
            | "dd"
            | "details"
            | "div"
            | "dl"
            | "dt"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "form"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "hr"
            | "li"
            | "main"
            | "nav"
            | "ol"
            | "p"
            | "pre"
            | "section"
            | "table"
            | "td"
            | "th"
            | "tr"
            | "ul"
    )
}

pub(super) struct RenderedLine {
    /// The line's text, with runs of white space collapsed.
    pub text: String,
    /// The text node the line begins in, and where in it.
    pub node: NodeId,
    pub offset: usize,
    /// The nearest element that begins and ends lines round it.
    pub block: NodeId,
}

struct LineReader<'a> {
    tree: &'a Tree,
    limit: usize,
    lines: Vec<RenderedLine>,
    current: Option<RenderedLine>,
}

impl LineReader<'_> {
    fn end_line(&mut self) {
        if let Some(mut line) = self.current.take() {
            let end = crate::js_text::trim_end(&line.text).len();
            line.text.truncate(end);
            line.text.drain(..line.text.len() - trim(&line.text).len());
            self.lines.push(line);
        }
    }

    fn write(&mut self, piece: &str, node: NodeId, offset: usize, block: NodeId) {
        if is_blank(piece) {
            if let Some(line) = &mut self.current {
                line.text.push(' ');
            }

            return;
        }

        let line = self.current.get_or_insert_with(|| RenderedLine {
            text: String::new(),
            node,
            offset,
            block,
        });

        push_collapsed(&mut line.text, piece);
    }

    /// Reads a node's text into lines. A block element or a `<br>` ends a
    /// line, and so does a line break inside `<pre>`.
    fn visit(&mut self, node: NodeId, block: NodeId, is_preformatted: bool) {
        if self.lines.len() >= self.limit {
            return;
        }

        let tag = match &self.tree.node(node).data {
            NodeData::Text(text) if is_preformatted => {
                let mut offset = 0;

                for piece in text.split('\n') {
                    if offset > 0 {
                        self.end_line();
                    }

                    self.write(piece, node, offset, block);
                    offset += piece.len() + 1;
                }

                return;
            }
            NodeData::Text(text) => {
                self.write(text, node, 0, block);

                return;
            }
            NodeData::Element(element) => &*element.name.local,
            NodeData::Root | NodeData::Comment(_) => return,
        };

        if is_silent(tag) {
            return;
        }

        if tag == "br" {
            self.end_line();

            return;
        }

        let ends_lines = is_block(tag);
        let is_preformatted = is_preformatted || tag == "pre";
        let tree = self.tree;

        if ends_lines {
            self.end_line();
        }

        for child in tree.children(node) {
            self.visit(
                child,
                if ends_lines { node } else { block },
                is_preformatted,
            );
        }

        if ends_lines {
            self.end_line();
        }
    }
}

impl Tree {
    /// An element's text as the lines a reader would see, no more than a
    /// limit. Blank lines are left out.
    pub fn first_rendered_lines(&self, root: NodeId, limit: usize) -> Vec<RenderedLine> {
        let mut reader = LineReader {
            tree: self,
            limit,
            lines: Vec::new(),
            current: None,
        };

        reader.visit(root, root, false);
        reader.end_line();
        reader.lines.truncate(limit);
        reader.lines
    }

    pub fn rendered_lines(&self, root: NodeId) -> Vec<RenderedLine> {
        self.first_rendered_lines(root, usize::MAX)
    }

    fn is_tracking_pixel(&self, id: NodeId) -> bool {
        ["width", "height"]
            .iter()
            .all(|side| matches!(self.attribute(id, side), Some("0" | "1")))
    }

    /// Whether a node shows the reader anything: text or media.
    pub fn has_visible_content(&self, id: NodeId) -> bool {
        match &self.node(id).data {
            NodeData::Text(text) => !is_blank(text),
            NodeData::Root | NodeData::Comment(_) => false,
            NodeData::Element(element) => {
                let tag = &*element.name.local;

                if is_silent(tag) {
                    false
                } else if is_media(tag) {
                    !self.is_tracking_pixel(id)
                } else {
                    self.children(id)
                        .any(|child| self.has_visible_content(child))
                }
            }
        }
    }

    pub fn is_silent(&self, id: NodeId) -> bool {
        self.tag(id).is_some_and(is_silent)
    }

    fn texts(&self, id: NodeId) -> impl Iterator<Item = &str> {
        std::iter::once(id)
            .chain(self.descendants(id))
            .filter_map(|node| self.text(node))
    }

    /// All of a node's text with white space collapsed, or nothing when that
    /// is longer than any header line. Stops reading there, so asking it of
    /// one element inside another costs no more than the elements do.
    pub fn short_text(&self, id: NodeId, max_length: usize) -> Option<String> {
        let mut text = String::new();
        let mut length = 0;
        let mut after_space = false;

        for c in self.texts(id).flat_map(str::chars) {
            if is_space(c) {
                after_space = true;
                continue;
            }

            if after_space && !text.is_empty() {
                text.push(' ');
                length += 1;
            }

            text.push(c);
            length += c.len_utf16();
            after_space = false;

            if length > max_length {
                return None;
            }
        }

        Some(text)
    }

    /// Whether an element holds more text than a limit, hidden text included.
    pub fn is_text_longer_than(&self, id: NodeId, limit: usize) -> bool {
        self.texts(id)
            .scan(0, |length, text| {
                *length += text.encode_utf16().count();
                Some(*length)
            })
            .any(|length| length > limit)
    }
}
