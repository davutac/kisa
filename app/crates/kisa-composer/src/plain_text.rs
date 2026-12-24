//! The tree as plain text: the text part of the message, and what copying puts on the clipboard.
//!
//! Tiptap's `getText` puts a blank line before every block it enters, wrappers included, unless
//! nothing comes before it. A list item is therefore three blocks: the list, the item, and its
//! paragraph.

use crate::tree::Node;

const SEPARATOR: &str = "\n\n";

pub(crate) fn to_text(nodes: &[Node]) -> String {
    let mut out = Text {
        text: String::new(),
        first: true,
    };
    out.nodes(nodes);
    out.text
}

struct Text {
    text: String,
    /// The document's first block starts at its very beginning and so gets no separator. The blocks
    /// inside it do.
    first: bool,
}

impl Text {
    fn enter(&mut self) {
        if self.first {
            self.first = false;
        } else {
            self.text.push_str(SEPARATOR);
        }
    }

    fn nodes(&mut self, nodes: &[Node]) {
        for node in nodes {
            self.enter();
            match node {
                Node::Paragraph(inlines) => {
                    for inline in inlines {
                        self.text.push_str(&inline.leaf.plain());
                    }
                }
                Node::List(list) => {
                    for item in &list.items {
                        self.enter();
                        self.nodes(item);
                    }
                }
                Node::Quote(children) => self.nodes(children),
                Node::Code { text, .. } => self.text.push_str(text),
                Node::Rule => {}
            }
        }
    }
}

/// The text of a selection. `nodes` is the document cut down to the selection. The blocks the
/// selection starts inside of were entered before it, so they get no separator.
pub(crate) fn selection_text(nodes: &[Node]) -> String {
    let text = to_text(nodes);
    text[SEPARATOR.len() * leading_wrappers(nodes)..].to_owned()
}

/// How many blocks are entered between the first block and the first content.
fn leading_wrappers(nodes: &[Node]) -> usize {
    match nodes.first() {
        Some(Node::List(list)) => {
            1 + list.items.first().map_or(0, |item| {
                usize::from(!item.is_empty()) + leading_wrappers(item)
            })
        }
        Some(Node::Quote(children)) => {
            usize::from(!children.is_empty()) + leading_wrappers(children)
        }
        _ => 0,
    }
}
