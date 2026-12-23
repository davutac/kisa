//! The document as Tiptap's schema has it. Everything that is sent goes through this tree, so the
//! HTML and the plain text can't disagree about what the document holds.
//!
//! These types hold what someone wrote, so none of them implements `Debug`.

/// What Kisa's links carry when the HTML doesn't say otherwise.
pub(crate) const LINK_TARGET: &str = "_blank";
pub(crate) const LINK_REL: &str = "noopener noreferrer nofollow";

#[derive(Clone, PartialEq)]
pub(crate) enum Node {
    Paragraph(Vec<Inline>),
    List(List),
    Quote(Vec<Node>),
    Code {
        language: Option<String>,
        text: String,
    },
    Rule,
}

#[derive(Clone, PartialEq)]
pub(crate) struct List {
    pub ordered: bool,
    pub start: i64,
    /// The `type` attribute of an `<ol>`, as in `type="a"`.
    pub kind: Option<String>,
    /// Every item starts with a paragraph.
    pub items: Vec<Vec<Node>>,
}

impl List {
    pub fn new(ordered: bool) -> Self {
        Self {
            ordered,
            start: 1,
            kind: None,
            items: Vec::new(),
        }
    }

    /// Whether its markers are the plain `1.`, `2.`, `3.` (or bullets) the editor draws.
    pub fn has_plain_markers(&self) -> bool {
        !self.ordered || (self.start == 1 && self.kind.is_none())
    }
}

#[derive(Clone, PartialEq)]
pub(crate) struct Inline {
    pub leaf: Leaf,
    pub marks: Marks,
}

#[derive(Clone, PartialEq)]
pub(crate) enum Leaf {
    Text(String),
    Break,
    /// A template variable, as its expression without the braces.
    Variable(String),
    /// An image attached to the message. `src` is a `cid:` address.
    Image {
        src: String,
        name: String,
    },
}

impl Leaf {
    /// What the plain text part of the message has for it.
    pub fn plain(&self) -> String {
        match self {
            Leaf::Text(text) => text.clone(),
            Leaf::Break => "\n".into(),
            Leaf::Variable(expression) => variable_label(expression),
            Leaf::Image { name, .. } => image_label(name),
        }
    }
}

pub(crate) fn variable_label(expression: &str) -> String {
    format!("{{{{{expression}}}}}")
}

pub(crate) fn image_label(name: &str) -> String {
    format!("[Image: {name}]")
}

#[derive(Clone, PartialEq, Default)]
pub(crate) struct Marks {
    pub link: Option<Link>,
    pub bold: bool,
    pub code: bool,
    pub italic: bool,
    pub strike: bool,
    pub underline: bool,
}

impl Marks {
    /// Inline code allows no other mark, whichever came first.
    pub fn with(mut self, mark: MarkKind) -> Self {
        if mark == MarkKind::Code {
            return Marks {
                code: true,
                ..Marks::default()
            };
        }
        if self.code {
            return self;
        }
        match mark {
            MarkKind::Link(link) => self.link = Some(link),
            MarkKind::Bold => self.bold = true,
            MarkKind::Italic => self.italic = true,
            MarkKind::Strike => self.strike = true,
            MarkKind::Underline => self.underline = true,
            MarkKind::Code => {}
        }
        self
    }

    /// The marks from the outermost element to the innermost.
    pub fn nested(&self) -> Vec<MarkKind> {
        let mut out = Vec::new();
        if let Some(link) = &self.link {
            out.push(MarkKind::Link(link.clone()));
        }
        for (on, mark) in [
            (self.bold, MarkKind::Bold),
            (self.code, MarkKind::Code),
            (self.italic, MarkKind::Italic),
            (self.strike, MarkKind::Strike),
            (self.underline, MarkKind::Underline),
        ] {
            if on {
                out.push(mark);
            }
        }
        out
    }
}

#[derive(Clone, PartialEq)]
pub(crate) enum MarkKind {
    Link(Link),
    Bold,
    Code,
    Italic,
    Strike,
    Underline,
}

#[derive(Clone, PartialEq)]
pub(crate) struct Link {
    pub href: String,
    pub target: String,
    pub rel: String,
    pub class: Option<String>,
    pub title: Option<String>,
}

impl Link {
    pub fn to(href: impl Into<String>) -> Self {
        Self {
            href: href.into(),
            target: LINK_TARGET.into(),
            rel: LINK_REL.into(),
            class: None,
            title: None,
        }
    }
}

/// Adds inline content, joining text that carries the same marks, so equal documents compare equal.
pub(crate) fn push_inline(inlines: &mut Vec<Inline>, inline: Inline) {
    if let Leaf::Text(text) = &inline.leaf {
        if text.is_empty() {
            return;
        }
        if let Some(Inline {
            leaf: Leaf::Text(before),
            marks,
        }) = inlines.last_mut()
            && *marks == inline.marks
        {
            before.push_str(text);
            return;
        }
    }
    inlines.push(inline);
}

/// Whether nothing was written: no text, line break, rule, image or variable anywhere.
pub(crate) fn is_empty(nodes: &[Node]) -> bool {
    nodes.iter().all(|node| match node {
        Node::Paragraph(inlines) => inlines.is_empty(),
        Node::List(list) => list.items.iter().all(|item| is_empty(item)),
        Node::Quote(children) => is_empty(children),
        Node::Code { text, .. } => text.is_empty(),
        Node::Rule => false,
    })
}
