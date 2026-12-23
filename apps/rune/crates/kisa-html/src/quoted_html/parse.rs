//! Reads a message into a `Tree`, as a browser would, within bounds.
//!
//! An HTML5 parser is not linear on every input: each tag looks through the
//! elements still open, each attribute through those before it, and closing a
//! block can write a hundred open formatting elements out again. So the
//! parser is fed in pieces, and a message that pushes any of these past what
//! real mail comes near is given up on, and shown whole.

use std::borrow::Cow;
use std::cell::{Cell, Ref, RefCell};
use std::collections::{HashMap, HashSet};

use html5ever::buffer_queue::BufferQueue;
use html5ever::interface::{ElemName, ElementFlags, NodeOrText};
use html5ever::tendril::StrTendril;
use html5ever::tokenizer::{Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts};
use html5ever::tree_builder::{QuirksMode, TreeBuilder, TreeBuilderOpts, TreeSink};
use html5ever::{Attribute, LocalName, Namespace, QualName, TokenizerResult};

use super::tree::{ElementData, NodeData, NodeId, Tree};

/// How deep elements may nest, which is where Chromium stops nesting them too.
const MAX_DEPTH: usize = 512;

/// More nodes than a message of the longest length read can write out by
/// itself, so only one that has the parser repeat elements reaches it.
const MAX_NODES: usize = 600_000;

/// How many attributes one tag may have. A tag's attributes are known only at
/// its end, so what is counted is every place one could start since the last
/// thing the parser finished reading: a long comment counts as well.
const MAX_ATTRIBUTES: usize = 20_000;

/// How much is read between two looks at the bounds.
const PIECE_LENGTH: usize = 8 * 1024;

struct Sink {
    tree: RefCell<Tree>,
    /// How deep each node was put, to notice deep nesting while it grows.
    depths: RefCell<Vec<u32>>,
    deepest: Cell<u32>,
    /// The names already on an element that was given attributes again, as a
    /// second `<body>` tag does to the first. There can be many of those.
    known_attributes: RefCell<HashMap<NodeId, HashSet<LocalName>>>,
}

struct Name<'a>(Ref<'a, QualName>);

impl std::fmt::Debug for Name<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl ElemName for Name<'_> {
    fn ns(&self) -> &Namespace {
        &self.0.ns
    }

    fn local_name(&self) -> &LocalName {
        &self.0.local
    }
}

static NOT_AN_ELEMENT: std::sync::LazyLock<QualName> =
    std::sync::LazyLock::new(|| QualName::new(None, html5ever::ns!(), LocalName::from("")));

impl Sink {
    fn create(&self, data: NodeData) -> NodeId {
        self.depths.borrow_mut().push(0);
        self.tree.borrow_mut().create(data)
    }

    fn is_past_bounds(&self) -> bool {
        self.deepest.get() as usize > MAX_DEPTH || self.tree.borrow().len() > MAX_NODES
    }

    fn placed(&self, child: NodeId, parent: NodeId) {
        let mut depths = self.depths.borrow_mut();
        let depth = depths[parent.index()] + 1;
        depths[child.index()] = depth;
        self.deepest.set(self.deepest.get().max(depth));
    }
}

impl TreeSink for Sink {
    type Handle = NodeId;
    type Output = Tree;
    type ElemName<'a> = Name<'a>;

    fn finish(self) -> Tree {
        self.tree.into_inner()
    }

    fn parse_error(&self, _msg: Cow<'static, str>) {}

    fn get_document(&self) -> NodeId {
        Tree::DOCUMENT
    }

    fn elem_name<'a>(&'a self, target: &'a NodeId) -> Name<'a> {
        Name(Ref::map(self.tree.borrow(), |tree| {
            tree.element(*target)
                .map_or(&*NOT_AN_ELEMENT, |element| &element.name)
        }))
    }

    fn create_element(
        &self,
        name: QualName,
        attributes: Vec<Attribute>,
        flags: ElementFlags,
    ) -> NodeId {
        let template = flags.template.then(|| self.create(NodeData::Root));

        self.create(NodeData::Element(ElementData {
            name,
            attributes,
            template,
        }))
    }

    fn create_comment(&self, text: StrTendril) -> NodeId {
        self.create(NodeData::Comment(text.into()))
    }

    fn create_pi(&self, target: StrTendril, data: StrTendril) -> NodeId {
        // The HTML parser reads a processing instruction as a comment.
        self.create(NodeData::Comment(format!("?{target} {data}")))
    }

    fn append(&self, parent: &NodeId, child: NodeOrText<NodeId>) {
        let child = match child {
            NodeOrText::AppendNode(node) => node,
            NodeOrText::AppendText(text) => {
                let last = self.tree.borrow().node(*parent).last_child;

                if let Some(last) = last
                    && let Some(before) = self.tree.borrow_mut().text_mut(last)
                {
                    before.push_str(&text);
                    return;
                }

                self.create(NodeData::Text(text.into()))
            }
        };

        self.tree.borrow_mut().append(*parent, child);
        self.placed(child, *parent);
    }

    fn append_before_sibling(&self, sibling: &NodeId, new_node: NodeOrText<NodeId>) {
        let new_node = match new_node {
            NodeOrText::AppendNode(node) => node,
            NodeOrText::AppendText(text) => {
                let previous = self.tree.borrow().node(*sibling).previous;

                if let Some(previous) = previous
                    && let Some(before) = self.tree.borrow_mut().text_mut(previous)
                {
                    before.push_str(&text);
                    return;
                }

                self.create(NodeData::Text(text.into()))
            }
        };

        self.tree.borrow_mut().insert_before(*sibling, new_node);

        let parent = self.tree.borrow().node(new_node).parent;

        if let Some(parent) = parent {
            self.placed(new_node, parent);
        }
    }

    fn append_based_on_parent_node(
        &self,
        element: &NodeId,
        prev_element: &NodeId,
        child: NodeOrText<NodeId>,
    ) {
        let has_parent = self.tree.borrow().node(*element).parent.is_some();

        if has_parent {
            self.append_before_sibling(element, child);
        } else {
            self.append(prev_element, child);
        }
    }

    fn append_doctype_to_document(&self, _: StrTendril, _: StrTendril, _: StrTendril) {}

    fn get_template_contents(&self, target: &NodeId) -> NodeId {
        let contents = self
            .tree
            .borrow()
            .element(*target)
            .and_then(|element| element.template);

        let Some(contents) = contents else {
            return *target;
        };

        // Content is no child of its template, but templates in templates
        // nest all the same.
        let mut depths = self.depths.borrow_mut();
        depths[contents.index()] = depths[target.index()];
        contents
    }

    fn same_node(&self, x: &NodeId, y: &NodeId) -> bool {
        x == y
    }

    fn set_quirks_mode(&self, mode: QuirksMode) {
        self.tree.borrow_mut().quirks_mode = mode;
    }

    fn add_attrs_if_missing(&self, target: &NodeId, attributes: Vec<Attribute>) {
        let mut tree = self.tree.borrow_mut();

        let Some(element) = tree.element_mut(*target) else {
            return;
        };

        let mut known = self.known_attributes.borrow_mut();

        let known = known.entry(*target).or_insert_with(|| {
            element
                .attributes
                .iter()
                .map(|attribute| attribute.name.local.clone())
                .collect()
        });

        element.attributes.extend(
            attributes
                .into_iter()
                .filter(|attribute| known.insert(attribute.name.local.clone())),
        );
    }

    fn remove_from_parent(&self, target: &NodeId) {
        self.tree.borrow_mut().detach(*target);
    }

    fn reparent_children(&self, node: &NodeId, new_parent: &NodeId) {
        self.tree.borrow_mut().move_children(*node, *new_parent);
    }

    // `DOMParser`, which the split was written against, never makes one.
    fn allow_declarative_shadow_roots(&self, _intended_parent: &NodeId) -> bool {
        false
    }
}

/// The tree builder, with a count of the tokens it has been given.
struct CountedBuilder {
    builder: TreeBuilder<NodeId, Sink>,
    tokens: Cell<u64>,
}

impl TokenSink for CountedBuilder {
    type Handle = NodeId;

    fn process_token(&self, token: Token, line_number: u64) -> TokenSinkResult<NodeId> {
        if !matches!(token, Token::ParseError(_)) {
            self.tokens.set(self.tokens.get() + 1);
        }

        self.builder.process_token(token, line_number)
    }

    fn end(&self) {
        self.builder.end();
    }

    fn adjusted_current_node_present_but_not_in_html_namespace(&self) -> bool {
        self.builder
            .adjusted_current_node_present_but_not_in_html_namespace()
    }
}

/// How many places in some markup an attribute's name could start: after
/// white space, a `/` or a quote.
fn possible_attributes(piece: &str) -> usize {
    let is_boundary = |byte: u8| matches!(byte, b'\t'..=b'\r' | b' ' | b'/' | b'"' | b'\'');

    piece
        .as_bytes()
        .windows(2)
        .filter(|pair| is_boundary(pair[0]) && !is_boundary(pair[1]))
        .count()
}

/// The first part of some text, about as long as a piece, and the rest.
fn split_piece(text: &str) -> (&str, &str) {
    let mut end = text.len().min(PIECE_LENGTH);

    while !text.is_char_boundary(end) {
        end += 1;
    }

    text.split_at(end)
}

/// The document some HTML makes, as `DOMParser` reads it: nothing runs or
/// loads, and `<noscript>` holds elements. Nothing for a message past the
/// bounds above.
pub(super) fn parse_document(html: &str) -> Option<Tree> {
    let sink = Sink {
        tree: RefCell::new(Tree::new()),
        depths: RefCell::new(vec![0]),
        deepest: Cell::new(0),
        known_attributes: RefCell::default(),
    };

    let builder = TreeBuilder::new(
        sink,
        TreeBuilderOpts {
            scripting_enabled: false,
            ..TreeBuilderOpts::default()
        },
    );

    let tokenizer = Tokenizer::new(
        CountedBuilder {
            builder,
            tokens: Cell::new(0),
        },
        TokenizerOpts {
            discard_bom: false,
            ..TokenizerOpts::default()
        },
    );

    let input = BufferQueue::default();
    let mut rest = html;
    let mut pending_attributes = 0;

    while !rest.is_empty() {
        let (piece, after) = split_piece(rest);
        rest = after;

        let tokens = tokenizer.sink.tokens.get();
        input.push_back(StrTendril::from(piece));

        // A script ends a turn early, waiting to be run. None is here.
        while !matches!(tokenizer.feed(&input), TokenizerResult::Done) {}

        pending_attributes = possible_attributes(piece)
            + if tokenizer.sink.tokens.get() == tokens {
                pending_attributes
            } else {
                0
            };

        if pending_attributes > MAX_ATTRIBUTES || tokenizer.sink.builder.sink.is_past_bounds() {
            return None;
        }
    }

    tokenizer.end();

    let sink = tokenizer.sink.builder.sink;

    if sink.is_past_bounds() {
        return None;
    }

    let tree = sink.finish();

    // Mending misnested formatting moves elements, so the depths noted while
    // reading are close but not exact. What walks the tree relies on this.
    (tree.depth_below(Tree::DOCUMENT) <= MAX_DEPTH).then_some(tree)
}
