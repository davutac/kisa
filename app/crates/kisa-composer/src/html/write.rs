//! The tree as the HTML Kisa sends and stores, byte for byte what Tiptap's `getHTML` gives.

use crate::tree::{Inline, Leaf, Link, MarkKind, Node, variable_label};

pub(crate) fn to_html(nodes: &[Node]) -> String {
    let mut out = String::new();
    write_nodes(&mut out, nodes);
    out
}

fn write_nodes(out: &mut String, nodes: &[Node]) {
    for node in nodes {
        match node {
            Node::Paragraph(inlines) => {
                out.push_str("<p>");
                write_inlines(out, inlines);
                out.push_str("</p>");
            }
            Node::List(list) => {
                let tag = if list.ordered { "ol" } else { "ul" };
                out.push('<');
                out.push_str(tag);
                if list.ordered {
                    if list.start != 1 {
                        attribute(out, "start", &list.start.to_string());
                    }
                    if let Some(kind) = &list.kind {
                        attribute(out, "type", kind);
                    }
                }
                out.push('>');
                for item in &list.items {
                    out.push_str("<li>");
                    write_nodes(out, item);
                    out.push_str("</li>");
                }
                out.push_str("</");
                out.push_str(tag);
                out.push('>');
            }
            Node::Quote(children) => {
                out.push_str("<blockquote>");
                write_nodes(out, children);
                out.push_str("</blockquote>");
            }
            Node::Code { language, text } => {
                out.push_str("<pre><code");
                if let Some(language) = language {
                    attribute(out, "class", &format!("language-{language}"));
                }
                out.push('>');
                escape_text(out, text);
                out.push_str("</code></pre>");
            }
            Node::Rule => out.push_str("<hr>"),
        }
    }
}

/// Neighbours keep the elements they share open, from the outside in, so `<strong>a<em>b</em>
/// </strong>` stays one bold run.
fn write_inlines(out: &mut String, inlines: &[Inline]) {
    let mut open: Vec<MarkKind> = Vec::new();
    for inline in inlines {
        let marks = inline.marks.nested();
        let shared = open.iter().zip(&marks).take_while(|(a, b)| a == b).count();
        close_marks(out, &mut open, shared);
        for mark in marks.into_iter().skip(shared) {
            open_mark(out, &mark);
            open.push(mark);
        }
        write_leaf(out, &inline.leaf);
    }
    close_marks(out, &mut open, 0);
}

fn close_marks(out: &mut String, open: &mut Vec<MarkKind>, keep: usize) {
    for mark in open.drain(keep..).rev() {
        out.push_str("</");
        out.push_str(tag_of(&mark));
        out.push('>');
    }
}

fn open_mark(out: &mut String, mark: &MarkKind) {
    out.push('<');
    out.push_str(tag_of(mark));
    if let MarkKind::Link(Link {
        href,
        target,
        rel,
        class,
        title,
    }) = mark
    {
        attribute(out, "target", target);
        attribute(out, "rel", rel);
        if let Some(class) = class {
            attribute(out, "class", class);
        }
        attribute(out, "href", href);
        if let Some(title) = title {
            attribute(out, "title", title);
        }
    }
    out.push('>');
}

fn tag_of(mark: &MarkKind) -> &'static str {
    match mark {
        MarkKind::Link(_) => "a",
        MarkKind::Bold => "strong",
        MarkKind::Code => "code",
        MarkKind::Italic => "em",
        MarkKind::Strike => "s",
        MarkKind::Underline => "u",
    }
}

fn write_leaf(out: &mut String, leaf: &Leaf) {
    match leaf {
        Leaf::Text(text) => escape_text(out, text),
        Leaf::Break => out.push_str("<br>"),
        Leaf::Variable(expression) => {
            out.push_str("<span class=\"template-variable\"");
            attribute(out, "data-template-variable", expression);
            out.push('>');
            escape_text(out, &variable_label(expression));
            out.push_str("</span>");
        }
        Leaf::Image { src, name } => {
            out.push_str("<img");
            attribute(out, "alt", name);
            attribute(out, "src", src);
            out.push('>');
        }
    }
}

pub(crate) fn escape_text(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            _ => out.push(c),
        }
    }
}

/// Escapes as Chromium's serializer does, which has escaped `<` and `>` here too since version 138.
fn attribute(out: &mut String, name: &str, value: &str) {
    out.push(' ');
    out.push_str(name);
    out.push_str("=\"");
    for c in value.chars() {
        match c {
            '"' => out.push_str("&quot;"),
            _ => escape_text(out, c.encode_utf8(&mut [0; 4])),
        }
    }
    out.push('"');
}
