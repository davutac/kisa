//! The parsed page as a small owned tree, with Tiptap's clean-up of it applied.

use html5ever::tendril::TendrilSink;
use html5ever::tree_builder::TreeBuilderOpts;
use html5ever::{ParseOpts, parse_document};
use markup5ever_rcdom::{Handle, NodeData, RcDom};

/// Chromium stops nesting elements here too. The walks over this tree are recursive, so it also
/// bounds how much stack a hostile page can take.
const MAX_DEPTH: usize = 512;

pub(super) enum Dom {
    Text(String),
    Element(Element),
    /// Dropped from the document, but it still sits between its neighbours.
    Comment,
}

pub(super) struct Element {
    pub name: String,
    pub attributes: Vec<(String, String)>,
    pub children: Vec<Dom>,
}

impl Element {
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    fn is_list(&self) -> bool {
        matches!(self.name.as_str(), "ul" | "ol")
    }
}

/// The children of `<body>`. Scripts don't run and nothing is fetched: this only builds a tree.
pub(super) fn read_body(html: &str) -> Vec<Dom> {
    let options = ParseOpts {
        tree_builder: TreeBuilderOpts {
            scripting_enabled: false,
            ..TreeBuilderOpts::default()
        },
        ..ParseOpts::default()
    };
    let page = parse_document(RcDom::default(), options).one(format!("<body>{html}</body>"));
    find_body(&page.document)
        .map(|body| read_children(&body, 0))
        .unwrap_or_default()
}

fn find_body(document: &Handle) -> Option<Handle> {
    let named = |parent: &Handle, tag: &str| {
        parent
            .children
            .borrow()
            .iter()
            .find(|child| matches!(&child.data, NodeData::Element { name, .. } if &*name.local == tag))
            .cloned()
    };
    named(&named(document, "html")?, "body")
}

fn read_children(parent: &Handle, depth: usize) -> Vec<Dom> {
    let mut out = Vec::new();
    for child in parent.children.borrow().iter() {
        match &child.data {
            NodeData::Text { contents } => {
                let text = contents.borrow().to_string();
                if !is_formatting_whitespace(&text) {
                    out.push(Dom::Text(text));
                }
            }
            NodeData::Comment { .. } => out.push(Dom::Comment),
            NodeData::Element { name, attrs, .. } => {
                let children = if depth < MAX_DEPTH {
                    read_children(child, depth + 1)
                } else {
                    Vec::new()
                };
                let attributes = attrs
                    .borrow()
                    .iter()
                    .map(|attribute| {
                        (
                            attribute.name.local.to_string(),
                            attribute.value.to_string(),
                        )
                    })
                    .collect();
                let mut element = Element {
                    name: name.local.to_string(),
                    attributes,
                    children,
                };
                if element.is_list() {
                    nest_stray_lists(&mut element);
                }
                out.push(Dom::Element(element));
            }
            _ => {}
        }
    }
    out
}

/// The line breaks people and tools put between tags. Tiptap removes them before parsing, even
/// inside `<pre>`.
fn is_formatting_whitespace(text: &str) -> bool {
    text == "\n"
        || (text.len() > 2
            && text.starts_with('\n')
            && text.chars().count() == 3
            && text.trim().is_empty())
}

/// A list directly inside a list belongs to the item above it.
fn nest_stray_lists(list: &mut Element) {
    let mut children: Vec<Dom> = Vec::with_capacity(list.children.len());
    let mut item: Option<usize> = None;
    for child in std::mem::take(&mut list.children) {
        let Dom::Element(element) = child else {
            children.push(child);
            continue;
        };
        if element.is_list()
            && let Some(Dom::Element(item)) = item.and_then(|at| children.get_mut(at))
        {
            item.children.push(Dom::Element(element));
            continue;
        }
        item = (element.name == "li").then_some(children.len());
        children.push(Dom::Element(element));
    }
    list.children = children;
}
