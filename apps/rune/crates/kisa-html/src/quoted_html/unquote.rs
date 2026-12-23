//! Turns a quote that was cut off into the message it quotes.

use html5ever::LocalName;

use super::range::{MAX_TEXT_SCAN_LENGTH, QuoteRange};
use super::tree::{NodeId, Tree};
use crate::js_text::trim_start;
use crate::quoted_text::headers::{
    MAX_HEADER_FIELDS, MAX_HEADER_LINE_LENGTH, attribution_line_count, is_header_field_line,
    is_original_message_line, is_outlook_from_line,
};

struct HeaderProgress {
    /// Whether the whole header is off, so only spacers may still go.
    is_off: bool,
    /// How many fields of an Outlook header block are gone so far.
    fields: usize,
    /// Whether a blockquote may still be the quote's own wrapper. Under an
    /// Outlook header, or once one is unwrapped, a blockquote is something
    /// the quoted message itself quoted.
    may_unwrap: bool,
}

/// Empty elements that only space a quote from what is round it.
fn is_spacer_tag(tag: &str) -> bool {
    matches!(tag, "br" | "div" | "font" | "hr" | "p" | "span")
}

/// The length of a `>`, the white space before it, and one space after it.
fn quote_mark_len(text: &str) -> usize {
    let Some(rest) = trim_start(text).strip_prefix('>') else {
        return 0;
    };

    text.len() - rest.strip_prefix([' ', '\u{a0}']).unwrap_or(rest).len()
}

impl Tree {
    /// Moves a range into an element of its own. Text cut out of a `<pre>`
    /// goes into a copy of it, or it would lose its lines.
    pub(super) fn cut(&mut self, range: QuoteRange) -> NodeId {
        let container = self.create_element(LocalName::from("div"), Vec::new());
        let mut target = container;

        let copied = self
            .parent_element(range.first)
            .filter(|parent| self.keeps_white_space(*parent))
            .and_then(|parent| self.element(parent))
            .map(|parent| (parent.name.local.clone(), parent.attributes.clone()));

        if let Some((name, attributes)) = copied {
            target = self.create_element(name, attributes);
            self.append(container, target);
        }

        let mut node = Some(range.first);

        while let Some(current) = node {
            node = (current != range.last)
                .then(|| self.node(current).next)
                .flatten();

            self.append(target, current);
        }

        container
    }

    fn is_spacer(&self, id: NodeId) -> bool {
        self.tag(id).is_none_or(is_spacer_tag) && !self.has_visible_content(id)
    }

    fn is_quote_header(&self, id: NodeId) -> bool {
        self.is_attribution(id) || self.is_cite_prefix(id) || self.is_attribution_text(id)
    }

    /// How many header fields a node holds when it holds nothing else, as the
    /// block Outlook writes does: From, Sent, To, Subject.
    fn header_fields_in(&self, id: NodeId, header: &HeaderProgress) -> usize {
        let lines: Vec<String> = if self.element(id).is_some() {
            self.first_rendered_lines(id, MAX_HEADER_FIELDS + 1)
                .into_iter()
                .map(|line| line.text)
                .collect()
        } else {
            self.short_text(id, MAX_HEADER_LINE_LENGTH)
                .into_iter()
                .collect()
        };

        let is_header = lines.len() + header.fields <= MAX_HEADER_FIELDS
            && lines.iter().all(|line| is_header_field_line(line))
            && lines
                .first()
                .is_some_and(|first| header.fields > 0 || is_outlook_from_line(first));

        if is_header { lines.len() } else { 0 }
    }

    /// Takes a quote's one header off the top of an element: its attribution,
    /// or the fields of an Outlook block up to the blank line that ends them,
    /// and the spacers round it. What the quoted message said begins after
    /// that, so nothing else goes, not even a line of it that reads like a
    /// header.
    fn remove_quote_header(&mut self, root: NodeId, header: &mut HeaderProgress) {
        let mut next = self.node(root).first_child;
        let mut is_after_break = false;

        while let Some(child) = next {
            next = self.node(child).next;

            if self.is_silent(child) {
                continue;
            }

            let is_element = self.element(child).is_some();

            if self.is_spacer(child) {
                // One `<br>` only ends a field's line. An empty block, a
                // rule, or a second `<br>` is the blank line under the fields.
                let is_break = self.is_tag(child, "br");
                let is_blank_line = is_element && (!is_break || is_after_break);

                header.is_off |= header.fields > 0 && is_blank_line;
                is_after_break = is_break || (is_after_break && !is_element);
                self.detach(child);
                continue;
            }

            if header.is_off {
                return;
            }

            is_after_break = false;

            if self.is_quote_start(child) {
                // Outlook's block, with every field inside it.
                header.is_off = true;
                header.may_unwrap = false;
            } else if self
                .short_text(child, MAX_HEADER_LINE_LENGTH)
                .is_some_and(|text| is_original_message_line(&text))
            {
                // A rule over the fields, which follow it.
                header.may_unwrap = false;
            } else if self.is_quote_header(child) {
                header.is_off = true;
            } else {
                let fields = self.header_fields_in(child, header);

                // Not a header. If it is a wrapper round the whole quote, the
                // header is inside it, so the search is not over yet.
                if fields == 0 {
                    return;
                }

                header.fields += fields;
                header.may_unwrap = false;
            }

            self.detach(child);
        }
    }

    /// Puts a plain block where a blockquote was, so its text reads unquoted.
    fn without_quote_look(&mut self, blockquote: NodeId) -> NodeId {
        let direction = self
            .element(blockquote)
            .and_then(|element| {
                element
                    .attributes
                    .iter()
                    .find(|attribute| &*attribute.name.local == "dir")
            })
            .cloned();

        let block = self.create_element(LocalName::from("div"), direction.into_iter().collect());

        self.move_children(blockquote, block);
        self.insert_before(blockquote, block);
        self.detach(blockquote);

        block
    }

    /// The element that holds everything an element shows, if one does.
    fn only_visible_child(&self, id: NodeId) -> Option<NodeId> {
        let mut content = self
            .children(id)
            .filter(|child| self.has_visible_content(*child));

        let only = content.next()?;

        (content.next().is_none() && self.element(only).is_some()).then_some(only)
    }

    /// Turns a quote into the message it quotes: its header comes off, and the
    /// blockquote round what the message said becomes a plain block. Returns
    /// the element holding what the message said, where the older message it
    /// quotes in turn is looked for.
    pub(super) fn unquote(&mut self, quote: NodeId) -> NodeId {
        let mut header = HeaderProgress {
            is_off: false,
            fields: 0,
            may_unwrap: true,
        };

        let mut root = quote;

        loop {
            self.remove_quote_header(root, &mut header);

            let Some(only) = self.only_visible_child(root) else {
                return root;
            };

            if self.keeps_white_space(only) {
                if !header.is_off && header.fields == 0 {
                    self.remove_attribution_lines(only);
                }

                return root;
            }

            if self.is_tag(only, "blockquote") && header.may_unwrap {
                root = self.without_quote_look(only);
                header.is_off = true;
                header.may_unwrap = false;
            } else {
                root = only;
            }
        }
    }

    /// Takes an attribution off the top of text that no element sets apart,
    /// as in a `<pre>`: the lines of it that share one text node with what
    /// follows.
    fn remove_attribution_lines(&mut self, root: NodeId) {
        let lines = self.first_rendered_lines(root, 3);
        let texts: Vec<&str> = lines.iter().map(|line| line.text.as_str()).collect();
        let count = attribution_line_count(&texts);

        let (Some(first), Some(next)) = (lines.first(), lines.get(count)) else {
            return;
        };

        if count == 0 || lines[..=count].iter().any(|line| line.node != first.node) {
            return;
        }

        let range = first.offset..next.offset;

        if let Some(text) = self.text_mut(first.node) {
            text.replace_range(range, "");
        }
    }

    /// Takes one level of `>` off text that is quoted the plain-text way,
    /// when every line of it is.
    pub(super) fn remove_quote_marks(&mut self, root: NodeId) {
        if self.is_text_longer_than(root, MAX_TEXT_SCAN_LENGTH) {
            return;
        }

        let lines = self.rendered_lines(root);

        if !lines.iter().all(|line| line.text.starts_with('>')) {
            return;
        }

        // The lines of one node are written out again together, since taking
        // each mark out of a long text by itself would move the rest every
        // time.
        for in_node in lines.chunk_by(|one, other| one.node == other.node) {
            let Some(text) = in_node.first().and_then(|line| self.text_mut(line.node)) else {
                continue;
            };

            let mut unmarked = String::with_capacity(text.len());
            let mut copied = 0;

            for line in in_node {
                unmarked.push_str(&text[copied..line.offset]);
                copied = line.offset + quote_mark_len(&text[line.offset..]);
            }

            unmarked.push_str(&text[copied..]);
            *text = unmarked;
        }
    }
}
