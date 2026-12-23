//! HTML into the tree, as Tiptap's parser (ProseMirror's `DOMParser`) reads it with Kisa's schema.
//!
//! This follows the original's algorithm closely, names included, because its handling of stray
//! text, odd nesting and white space decides what a pasted or stored message turns into.
//!
//! It is also what makes foreign HTML safe: only the nodes and marks of the schema come out, so
//! scripts, handlers, remote images and links with unsafe schemes have nowhere to go.

use super::dom::{Dom, Element, read_body};
use super::style::Style;
use crate::link::is_allowed_href;
use crate::tree::{
    Inline, LINK_REL, LINK_TARGET, Leaf, Link, List, MarkKind, Marks, Node, push_inline,
};

pub(crate) fn parse(html: &str) -> Vec<Node> {
    let document = Context::new(0, Kind::Document, true, Spaces::Collapse);
    let mut parser = Parser {
        nodes: vec![document],
        open: 0,
        keep_spaces: false,
        last_id: 0,
    };
    parser.add_all(&read_body(html), &Marks::default());
    parser.finish()
}

enum Kind {
    Document,
    Quote,
    List(List),
    Item,
    Paragraph,
    Code(Option<String>),
}

/// What is about to be placed.
#[derive(Clone, Copy, PartialEq)]
enum Target {
    Text,
    /// A line break, image or variable: allowed wherever text is, except in a code block.
    Atom,
    Paragraph,
    Item,
    /// A list, quote, code block or rule.
    Block,
}

#[derive(Clone, Copy, PartialEq)]
enum Spaces {
    Collapse,
    Keep,
    /// Keeps line breaks as well.
    Full,
}

struct Context {
    /// Tells it from another context that was at the same depth before.
    id: usize,
    kind: Kind,
    /// Opened by an element rather than by the parser to make something fit.
    solid: bool,
    spaces: Spaces,
    /// Something was opened or put in here. `nodes` only has it once it closes.
    started: bool,
    nodes: Vec<Node>,
    items: Vec<Vec<Node>>,
    inlines: Vec<Inline>,
}

impl Context {
    fn new(id: usize, kind: Kind, solid: bool, spaces: Spaces) -> Self {
        Self {
            id,
            kind,
            solid,
            spaces,
            started: false,
            nodes: Vec::new(),
            items: Vec::new(),
            inlines: Vec::new(),
        }
    }

    fn holds_text(&self) -> bool {
        matches!(self.kind, Kind::Paragraph | Kind::Code(_))
    }

    /// The nodes to open so that `target` fits, or `None` if it can't.
    fn find_wrapping(&self, target: Target) -> Option<Vec<Kind>> {
        let is_text = matches!(target, Target::Text | Target::Atom);
        match self.kind {
            // An item has to start with a paragraph.
            Kind::Item if !self.started => match target {
                Target::Paragraph => Some(vec![]),
                _ if is_text => Some(vec![Kind::Paragraph]),
                _ => None,
            },
            Kind::Document | Kind::Quote | Kind::Item => Some(match target {
                Target::Text | Target::Atom => vec![Kind::Paragraph],
                Target::Item => vec![Kind::List(List::new(false))],
                Target::Paragraph | Target::Block => vec![],
            }),
            Kind::List(_) => match target {
                Target::Item => Some(vec![]),
                Target::Paragraph => Some(vec![Kind::Item]),
                Target::Text | Target::Atom => Some(vec![Kind::Item, Kind::Paragraph]),
                Target::Block => None,
            },
            Kind::Paragraph => is_text.then(Vec::new),
            Kind::Code(_) => (target == Target::Text).then(Vec::new),
        }
    }

    fn put(&mut self, child: Context) {
        let (kind, mut nodes, items, mut inlines) =
            (child.kind, child.nodes, child.items, child.inlines);
        if child.spaces == Spaces::Collapse {
            trim_end(&mut inlines);
        }
        if matches!(kind, Kind::Item | Kind::Quote) && nodes.is_empty() {
            nodes.push(Node::Paragraph(Vec::new()));
        }
        let node = match kind {
            Kind::Item => {
                self.items.push(nodes);
                return;
            }
            Kind::Document => return,
            Kind::Quote => Node::Quote(nodes),
            Kind::List(mut list) => {
                list.items = items;
                if list.items.is_empty() {
                    list.items.push(vec![Node::Paragraph(Vec::new())]);
                }
                Node::List(list)
            }
            Kind::Paragraph => Node::Paragraph(inlines),
            Kind::Code(language) => Node::Code {
                language,
                text: inlines.iter().map(|inline| inline.leaf.plain()).collect(),
            },
        };
        self.nodes.push(node);
    }
}

fn trim_end(inlines: &mut Vec<Inline>) {
    if let Some(Inline {
        leaf: Leaf::Text(text),
        ..
    }) = inlines.last_mut()
    {
        text.truncate(text.trim_end_matches(is_html_space).len());
        if text.is_empty() {
            inlines.pop();
        }
    }
}

struct Parser {
    nodes: Vec<Context>,
    /// The context content goes to. The ones above it are waiting to be closed.
    open: usize,
    keep_spaces: bool,
    last_id: usize,
}

impl Parser {
    fn top(&mut self) -> &mut Context {
        &mut self.nodes[self.open]
    }

    fn finish(mut self) -> Vec<Node> {
        self.open = 0;
        self.close_extra();
        let mut nodes = self
            .nodes
            .pop()
            .map(|document| document.nodes)
            .unwrap_or_default();
        if nodes.is_empty() {
            nodes.push(Node::Paragraph(Vec::new()));
        }
        nodes
    }

    fn add_all(&mut self, children: &[Dom], marks: &Marks) {
        for (at, child) in children.iter().enumerate() {
            match child {
                Dom::Text(text) => {
                    let after_break = at > 0
                        && matches!(&children[at - 1], Dom::Element(before) if before.name == "br");
                    self.add_text(text, marks, after_break);
                }
                Dom::Element(element) => self.add_element(element, marks),
                Dom::Comment => {}
            }
        }
    }

    fn add_text(&mut self, text: &str, marks: &Marks, after_break: bool) {
        let nothing_pending = self.open == self.nodes.len() - 1;
        let keep_spaces = self.keep_spaces;
        let top = self.top();
        let spaces = if keep_spaces && top.spaces == Spaces::Collapse {
            Spaces::Keep
        } else {
            top.spaces
        };
        if spaces != Spaces::Full && !top.holds_text() && text.chars().all(is_html_space) {
            return;
        }
        match spaces {
            Spaces::Collapse => {
                let mut value = collapse(text);
                if value.starts_with(' ') && nothing_pending {
                    let drop_it = match top.inlines.last() {
                        None => after_break || (top.nodes.is_empty() && top.items.is_empty()),
                        Some(Inline {
                            leaf: Leaf::Text(before),
                            ..
                        }) => after_break || before.ends_with(is_html_space),
                        Some(_) => after_break,
                    };
                    if drop_it {
                        value.remove(0);
                    }
                }
                self.insert_text(&value, marks);
            }
            // The line breaks of preserved text are breaks in a paragraph.
            Spaces::Keep if !matches!(top.kind, Kind::Code(_)) => {
                for (at, line) in text.replace("\r\n", "\n").split(['\n', '\r']).enumerate() {
                    if at > 0 {
                        self.insert_atom(Leaf::Break, marks);
                    }
                    self.insert_text(line, marks);
                }
            }
            Spaces::Keep | Spaces::Full => {
                self.insert_text(&text.replace("\r\n", "\n").replace('\r', "\n"), marks)
            }
        }
    }

    fn add_element(&mut self, element: &Element, marks: &Marks) {
        let style = Style::of(element);
        let outer_spaces = self.keep_spaces;
        if element.name == "pre" || style.keeps_spaces() {
            self.keep_spaces = true;
        }
        match read_rule(element, &style) {
            Rule::Drop => {}
            Rule::Open(kind) => {
                let target = match kind {
                    Kind::Paragraph => Target::Paragraph,
                    Kind::Item => Target::Item,
                    _ => Target::Block,
                };
                // Like the original, what doesn't fit anywhere leaves its content behind.
                let entered = self.find_place(target, false);
                if entered {
                    let spaces = if matches!(kind, Kind::Code(_)) {
                        Spaces::Full
                    } else {
                        self.top().spaces
                    };
                    self.enter(kind, true, spaces);
                }
                let start = self.top().id;
                self.add_all(&element.children, &style.apply(marks.clone()));
                if entered && self.sync(start) {
                    self.open -= 1;
                }
            }
            Rule::Mark(mark) => {
                self.add_all(&element.children, &style.apply(marks.clone()).with(mark))
            }
            Rule::Leaf(leaf) => {
                let is_break = leaf == Leaf::Break;
                if !self.insert_atom(leaf, &style.apply(marks.clone()))
                    && is_break
                    && self.top().holds_text()
                {
                    self.insert_text("\n", marks);
                }
            }
            Rule::Line => {
                if self.find_place(Target::Block, false) {
                    self.close_extra();
                    let top = self.top();
                    top.started = true;
                    top.nodes.push(Node::Rule);
                }
            }
            Rule::Through => {
                let is_block = is_block_tag(&element.name);
                if is_block && self.open > 0 && !self.top().inlines.is_empty() {
                    self.open -= 1;
                }
                let start = self.top().id;
                self.add_all(&element.children, &style.apply(marks.clone()));
                if is_block {
                    self.sync(start);
                }
            }
        }
        self.keep_spaces = outer_spaces;
    }

    fn insert_text(&mut self, text: &str, marks: &Marks) {
        if text.is_empty() {
            return;
        }
        // Blank text never closes an element to find a better place.
        let blank = text.chars().all(char::is_whitespace);
        if self.find_place(Target::Text, blank) {
            self.push(Leaf::Text(text.to_owned()), marks);
        }
    }

    fn insert_atom(&mut self, leaf: Leaf, marks: &Marks) -> bool {
        let placed = self.find_place(Target::Atom, leaf == Leaf::Break);
        if placed {
            self.push(leaf, marks);
        }
        placed
    }

    fn push(&mut self, leaf: Leaf, marks: &Marks) {
        self.close_extra();
        let top = self.top();
        top.started = true;
        let marks = if matches!(top.kind, Kind::Code(_)) {
            Marks::default()
        } else {
            marks.clone()
        };
        push_inline(&mut top.inlines, Inline { leaf, marks });
    }

    /// Finds the open node where `target` fits with the least change, closing what is inside it
    /// and opening what is missing. `cautious` keeps to the current element.
    fn find_place(&mut self, target: Target, cautious: bool) -> bool {
        let mut best: Option<(Vec<Kind>, usize)> = None;
        let mut penalty = 0;
        for depth in (0..=self.open).rev() {
            let context = &self.nodes[depth];
            if let Some(found) = context.find_wrapping(target)
                && best
                    .as_ref()
                    .is_none_or(|(route, _)| route.len() > found.len() + penalty)
            {
                let direct = found.is_empty();
                best = Some((found, depth));
                if direct {
                    break;
                }
            }
            if context.solid {
                if cautious {
                    break;
                }
                penalty += 2;
            }
        }
        let Some((route, depth)) = best else {
            return false;
        };
        self.sync(self.nodes[depth].id);
        for kind in route {
            let spaces = self.top().spaces;
            self.enter(kind, false, spaces);
        }
        true
    }

    fn enter(&mut self, kind: Kind, solid: bool, spaces: Spaces) {
        self.close_extra();
        self.top().started = true;
        self.last_id += 1;
        self.nodes
            .push(Context::new(self.last_id, kind, solid, spaces));
        self.open += 1;
    }

    fn close_extra(&mut self) {
        while self.nodes.len() > self.open + 1 {
            if let Some(child) = self.nodes.pop()
                && let Some(parent) = self.nodes.last_mut()
            {
                parent.put(child);
            }
        }
    }

    /// Goes back to an open context, unless something already closed it.
    fn sync(&mut self, id: usize) -> bool {
        for depth in (0..=self.open).rev() {
            let context = &mut self.nodes[depth];
            if context.id == id {
                self.open = depth;
                return true;
            }
            if self.keep_spaces && context.spaces == Spaces::Collapse {
                context.spaces = Spaces::Keep;
            }
        }
        false
    }
}

enum Rule {
    Open(Kind),
    Mark(MarkKind),
    Leaf(Leaf),
    Line,
    /// The element and what is in it are dropped.
    Drop,
    /// The element means nothing here, but what is in it does.
    Through,
}

fn read_rule(element: &Element, style: &Style) -> Rule {
    match element.name.as_str() {
        "p" => Rule::Open(Kind::Paragraph),
        "ul" => Rule::Open(Kind::List(List::new(false))),
        "ol" => Rule::Open(Kind::List(List {
            start: element
                .attribute("start")
                .and_then(read_integer)
                .unwrap_or(1),
            kind: element.attribute("type").map(str::to_owned),
            ..List::new(true)
        })),
        "li" => Rule::Open(Kind::Item),
        "blockquote" => Rule::Open(Kind::Quote),
        "pre" => Rule::Open(Kind::Code(read_language(element))),
        "hr" => Rule::Line,
        "br" => Rule::Leaf(Leaf::Break),
        "a" => read_link(element).map_or(Rule::Through, |link| Rule::Mark(MarkKind::Link(link))),
        "strong" => Rule::Mark(MarkKind::Bold),
        // Google Docs wraps what it copies in a bold element that isn't bold.
        "b" if style.get("font-weight") != Some("normal") => Rule::Mark(MarkKind::Bold),
        "em" => Rule::Mark(MarkKind::Italic),
        "i" if style.get("font-style") != Some("normal") => Rule::Mark(MarkKind::Italic),
        "s" | "del" | "strike" => Rule::Mark(MarkKind::Strike),
        "u" => Rule::Mark(MarkKind::Underline),
        "code" => Rule::Mark(MarkKind::Code),
        "img" => match element.attribute("src") {
            // Any other source would fetch from the network when the message is opened.
            Some(src) if src.starts_with("cid:") => Rule::Leaf(Leaf::Image {
                src: src.to_owned(),
                name: element.attribute("alt").unwrap_or("image").to_owned(),
            }),
            _ => Rule::Through,
        },
        "span" => element
            .attribute("data-template-variable")
            .map_or(Rule::Through, |expression| {
                Rule::Leaf(Leaf::Variable(expression.to_owned()))
            }),
        "head" | "noscript" | "object" | "script" | "style" | "title" => Rule::Drop,
        _ => Rule::Through,
    }
}

fn read_link(element: &Element) -> Option<Link> {
    let href = element
        .attribute("href")
        .filter(|href| !href.is_empty() && is_allowed_href(href))?;
    Some(Link {
        href: href.to_owned(),
        target: element
            .attribute("target")
            .unwrap_or(LINK_TARGET)
            .to_owned(),
        rel: element.attribute("rel").unwrap_or(LINK_REL).to_owned(),
        class: element.attribute("class").map(str::to_owned),
        title: element.attribute("title").map(str::to_owned),
    })
}

fn read_language(pre: &Element) -> Option<String> {
    let first = pre.children.iter().find_map(|child| match child {
        Dom::Element(element) => Some(element),
        _ => None,
    })?;
    first
        .attribute("class")?
        .split_ascii_whitespace()
        .find_map(|class| class.strip_prefix("language-"))
        .filter(|language| !language.is_empty())
        .map(str::to_owned)
}

/// The number a string starts with, as JavaScript's `parseInt` reads it.
fn read_integer(text: &str) -> Option<i64> {
    let text = text.trim_start();
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    text[..text.len() - digits.len() + end]
        .trim_start_matches('+')
        .parse()
        .ok()
}

fn is_block_tag(name: &str) -> bool {
    matches!(
        name,
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "body"
            | "canvas"
            | "dd"
            | "div"
            | "dl"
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
            | "hgroup"
            | "hr"
            | "li"
            | "noscript"
            | "ol"
            | "output"
            | "p"
            | "pre"
            | "section"
            | "table"
            | "tfoot"
            | "ul"
    )
}

/// The spaces HTML collapses. A no-break space isn't one.
fn is_html_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n' | '\u{c}')
}

fn collapse(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if !is_html_space(c) {
            out.push(c);
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out
}
