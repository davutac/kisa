//! Writes nodes back out as HTML, the way `innerHTML` and `outerHTML` do.

use html5ever::QualName;

use super::tree::{ElementData, NodeData, NodeId, Tree};

fn push_name(target: &mut String, name: &QualName) {
    if let Some(prefix) = name.prefix.as_ref().filter(|prefix| !prefix.is_empty()) {
        target.push_str(prefix);
        target.push(':');
    }

    target.push_str(&name.local);
}

fn push_text(target: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => target.push_str("&amp;"),
            '\u{a0}' => target.push_str("&nbsp;"),
            '<' => target.push_str("&lt;"),
            '>' => target.push_str("&gt;"),
            _ => target.push(c),
        }
    }
}

fn push_attribute_value(target: &mut String, value: &str) {
    for c in value.chars() {
        match c {
            '&' => target.push_str("&amp;"),
            '\u{a0}' => target.push_str("&nbsp;"),
            '"' => target.push_str("&quot;"),
            '<' => target.push_str("&lt;"),
            '>' => target.push_str("&gt;"),
            _ => target.push(c),
        }
    }
}

fn is_html(element: &ElementData) -> bool {
    element.name.ns == html5ever::ns!(html)
}

fn is_void(element: &ElementData) -> bool {
    is_html(element)
        && matches!(
            &*element.name.local,
            "area"
                | "base"
                | "basefont"
                | "bgsound"
                | "br"
                | "col"
                | "embed"
                | "frame"
                | "hr"
                | "img"
                | "input"
                | "keygen"
                | "link"
                | "meta"
                | "param"
                | "source"
                | "track"
                | "wbr"
        )
}

/// Whether text in an element is written as it is, since the parser will not
/// decode it either.
fn holds_raw_text(element: &ElementData) -> bool {
    is_html(element)
        && matches!(
            &*element.name.local,
            "iframe" | "noembed" | "noframes" | "plaintext" | "script" | "style" | "xmp"
        )
}

impl Tree {
    /// A node's children as HTML.
    pub fn inner_html(&self, id: NodeId) -> String {
        let mut html = String::new();
        self.push_children(&mut html, id);
        html
    }

    pub fn outer_html(&self, id: NodeId) -> String {
        let mut html = String::new();
        self.push_node(&mut html, id, false);
        html
    }

    // Recursion goes no deeper than a parsed message may nest.
    fn push_children(&self, html: &mut String, id: NodeId) {
        let element = self.element(id);
        let is_raw = element.is_some_and(holds_raw_text);

        let holder = element.and_then(|element| element.template).unwrap_or(id);

        for child in self.children(holder) {
            self.push_node(html, child, is_raw);
        }
    }

    fn push_node(&self, html: &mut String, id: NodeId, is_raw: bool) {
        match &self.node(id).data {
            NodeData::Root => self.push_children(html, id),
            NodeData::Text(text) if is_raw => html.push_str(text),
            NodeData::Text(text) => push_text(html, text),
            NodeData::Comment(text) => {
                html.push_str("<!--");
                html.push_str(text);
                html.push_str("-->");
            }
            NodeData::Element(element) => {
                html.push('<');
                push_name(html, &element.name);

                for attribute in &element.attributes {
                    html.push(' ');
                    push_name(html, &attribute.name);
                    html.push_str("=\"");
                    push_attribute_value(html, &attribute.value);
                    html.push('"');
                }

                html.push('>');

                if is_void(element) {
                    return;
                }

                self.push_children(html, id);
                html.push_str("</");
                push_name(html, &element.name);
                html.push('>');
            }
        }
    }

    /// An element's start tag alone, for a parser to apply its attributes to
    /// the element of its own of that name.
    pub fn start_tag(&self, id: NodeId) -> String {
        let mut html = String::new();

        if let Some(element) = self.element(id) {
            html.push('<');
            push_name(&mut html, &element.name);

            for attribute in &element.attributes {
                html.push(' ');
                push_name(&mut html, &attribute.name);
                html.push_str("=\"");
                html.push_str(&attribute.value.replace('&', "&amp;").replace('"', "&quot;"));
                html.push('"');
            }

            html.push('>');
        }

        html
    }
}
