//! A message's parsed document, as nodes that can be moved and removed.
//!
//! Nodes live in one list and point at each other by index, so a deep or wide
//! message is freed without recursion, and a removed node stays readable.

use html5ever::tree_builder::QuirksMode;
use html5ever::{Attribute, LocalName, QualName};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct NodeId(u32);

impl NodeId {
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

pub(super) struct ElementData {
    pub name: QualName,
    pub attributes: Vec<Attribute>,
    /// A `<template>`'s content, which is not among its children.
    pub template: Option<NodeId>,
}

pub(super) enum NodeData {
    /// A document, or the content of a template.
    Root,
    Element(ElementData),
    Text(String),
    Comment(String),
}

pub(super) struct Node {
    pub data: NodeData,
    pub parent: Option<NodeId>,
    pub previous: Option<NodeId>,
    pub next: Option<NodeId>,
    pub first_child: Option<NodeId>,
    pub last_child: Option<NodeId>,
}

pub(super) struct Tree {
    nodes: Vec<Node>,
    /// Class and id selectors ignore case in a document in quirks mode, which
    /// is any without a doctype.
    pub quirks_mode: QuirksMode,
}

impl Tree {
    pub const DOCUMENT: NodeId = NodeId(0);

    pub fn new() -> Self {
        let mut tree = Self {
            nodes: Vec::new(),
            quirks_mode: QuirksMode::NoQuirks,
        };

        tree.create(NodeData::Root);
        tree
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn create(&mut self, data: NodeData) -> NodeId {
        // The parser stops long before a message has this many nodes.
        let id = NodeId(u32::try_from(self.nodes.len()).unwrap_or(u32::MAX));

        self.nodes.push(Node {
            data,
            parent: None,
            previous: None,
            next: None,
            first_child: None,
            last_child: None,
        });

        id
    }

    pub fn create_element(&mut self, name: LocalName, attributes: Vec<Attribute>) -> NodeId {
        self.create(NodeData::Element(ElementData {
            name: QualName::new(None, html5ever::ns!(html), name),
            attributes,
            template: None,
        }))
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.index()]
    }

    fn node_mut(&mut self, id: NodeId) -> &mut Node {
        &mut self.nodes[id.index()]
    }

    pub fn element(&self, id: NodeId) -> Option<&ElementData> {
        match &self.node(id).data {
            NodeData::Element(element) => Some(element),
            _ => None,
        }
    }

    pub fn element_mut(&mut self, id: NodeId) -> Option<&mut ElementData> {
        match &mut self.node_mut(id).data {
            NodeData::Element(element) => Some(element),
            _ => None,
        }
    }

    pub fn text(&self, id: NodeId) -> Option<&str> {
        match &self.node(id).data {
            NodeData::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn text_mut(&mut self, id: NodeId) -> Option<&mut String> {
        match &mut self.node_mut(id).data {
            NodeData::Text(text) => Some(text),
            _ => None,
        }
    }

    /// An element's name without its namespace, or nothing for other nodes.
    pub fn tag(&self, id: NodeId) -> Option<&str> {
        self.element(id).map(|element| &*element.name.local)
    }

    pub fn is_tag(&self, id: NodeId, tag: &str) -> bool {
        self.tag(id) == Some(tag)
    }

    pub fn attribute(&self, id: NodeId, name: &str) -> Option<&str> {
        self.element(id)?
            .attributes
            .iter()
            .find(|attribute| &*attribute.name.local == name)
            .map(|attribute| &*attribute.value)
    }

    /// The element a node sits in. A document is no element.
    pub fn parent_element(&self, id: NodeId) -> Option<NodeId> {
        self.node(id)
            .parent
            .filter(|parent| self.element(*parent).is_some())
    }

    pub fn children(&self, id: NodeId) -> impl Iterator<Item = NodeId> {
        std::iter::successors(self.node(id).first_child, |child| self.node(*child).next)
    }

    /// The node after another in document order, inside a root.
    pub fn following(&self, id: NodeId, root: NodeId) -> Option<NodeId> {
        self.node(id)
            .first_child
            .or_else(|| self.following_outside(id, root))
    }

    /// The node after another in document order that is not inside it.
    fn following_outside(&self, id: NodeId, root: NodeId) -> Option<NodeId> {
        std::iter::successors(Some(id), |node| self.node(*node).parent)
            .take_while(|node| *node != root)
            .find_map(|node| self.node(node).next)
    }

    /// Everything inside a node, in document order.
    pub fn descendants(&self, root: NodeId) -> impl Iterator<Item = NodeId> {
        std::iter::successors(self.node(root).first_child, move |node| {
            self.following(*node, root)
        })
    }

    /// How far the deepest node inside another sits below it.
    pub fn depth_below(&self, root: NodeId) -> usize {
        let mut depth: usize = 0;
        let mut deepest = 0;
        let mut current = root;

        loop {
            if let Some(child) = self.node(current).first_child {
                depth += 1;
                deepest = deepest.max(depth);
                current = child;
                continue;
            }

            while current != root && self.node(current).next.is_none() {
                depth -= 1;

                let Some(parent) = self.node(current).parent else {
                    return deepest;
                };

                current = parent;
            }

            match self.node(current).next {
                Some(next) if current != root => current = next,
                _ => return deepest,
            }
        }
    }

    pub fn detach(&mut self, id: NodeId) {
        let node = self.node_mut(id);
        let (parent, previous, next) = (node.parent.take(), node.previous.take(), node.next.take());

        if let Some(previous) = previous {
            self.node_mut(previous).next = next;
        } else if let Some(parent) = parent {
            self.node_mut(parent).first_child = next;
        }

        if let Some(next) = next {
            self.node_mut(next).previous = previous;
        } else if let Some(parent) = parent {
            self.node_mut(parent).last_child = previous;
        }
    }

    pub fn append(&mut self, parent: NodeId, child: NodeId) {
        self.detach(child);

        let last = self.node_mut(parent).last_child.replace(child);
        let node = self.node_mut(child);
        node.parent = Some(parent);
        node.previous = last;

        match last {
            Some(last) => self.node_mut(last).next = Some(child),
            None => self.node_mut(parent).first_child = Some(child),
        }
    }

    pub fn insert_before(&mut self, sibling: NodeId, new: NodeId) {
        self.detach(new);

        let Some(parent) = self.node(sibling).parent else {
            return;
        };

        let previous = self.node_mut(sibling).previous.replace(new);
        let node = self.node_mut(new);
        node.parent = Some(parent);
        node.previous = previous;
        node.next = Some(sibling);

        match previous {
            Some(previous) => self.node_mut(previous).next = Some(new),
            None => self.node_mut(parent).first_child = Some(new),
        }
    }

    pub fn move_children(&mut self, from: NodeId, to: NodeId) {
        while let Some(child) = self.node(from).first_child {
            self.append(to, child);
        }
    }

    /// Cuts a text node in two and returns the second part.
    pub fn split_text(&mut self, id: NodeId, offset: usize) -> NodeId {
        let tail = self
            .text_mut(id)
            .map(|text| text.split_off(offset))
            .unwrap_or_default();

        let new = self.create(NodeData::Text(tail));

        match (self.node(id).next, self.node(id).parent) {
            (Some(next), _) => self.insert_before(next, new),
            (None, Some(parent)) => self.append(parent, new),
            (None, None) => {}
        }

        new
    }
}
