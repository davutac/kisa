//! From the tree to lines, and from lines back to the tree.
//!
//! Lines can't hold everything the tree can: a quote inside a quote, a list inside a quote, more
//! than one paragraph in an item, more than four levels of lists, a numbered list that doesn't
//! start at 1, a code block's language, or two lists that touch. Those come out as the nearest
//! thing a line can be, chosen so that what the editor shows is what gets sent once it is edited.
//! Until then `ComposerDoc` hands out the HTML it was given.

use rune::{Block, MAX_LIST_LEVEL, Mark, MarkRange};

use crate::flat::Flat;
use crate::tree::{
    Inline, Leaf, Link, List, MarkKind, Marks, Node, image_label, push_inline, variable_label,
};

const VARIABLE: &str = "var:";
const IMAGE: &str = "cid:";

/// The id of the chip for a template variable.
pub(crate) fn variable_pill(expression: &str) -> String {
    format!("{VARIABLE}{expression}")
}

pub(crate) fn flatten(nodes: &[Node]) -> Flat {
    let mut out = Flat::default();
    let mut touches_numbers = false;
    for node in nodes {
        match node {
            Node::Paragraph(inlines) => out.add(Block::Paragraph, inlines),
            Node::List(list) => {
                // The numbers would go on from the list above.
                if touches_numbers && list.ordered && list.has_plain_markers() {
                    out.add(Block::Paragraph, &[]);
                }
                out.add_list(list, 0);
            }
            Node::Quote(children) => out.add_quote(children, 0),
            Node::Code { text, .. } => {
                for line in text.split('\n') {
                    out.add(Block::Code, &[plain(line)]);
                }
            }
            Node::Rule => out.add(Block::Rule, &[]),
        }
        touches_numbers =
            matches!(node, Node::List(list) if list.ordered && list.has_plain_markers());
    }
    out
}

fn plain(text: &str) -> Inline {
    Inline {
        leaf: Leaf::Text(text.to_owned()),
        marks: Marks::default(),
    }
}

/// How a line starts when its marker has to be written out.
fn written_marker(list: &List, at: usize) -> String {
    if !list.ordered {
        return "• ".into();
    }
    let number = list
        .start
        .saturating_add(i64::try_from(at).unwrap_or(i64::MAX));
    let marker = match (list.kind.as_deref(), usize::try_from(number)) {
        (Some("a"), Ok(number @ 1..)) => letters(number, b'a'),
        (Some("A"), Ok(number @ 1..)) => letters(number, b'A'),
        (Some("i"), Ok(number @ 1..4000)) => roman(number),
        (Some("I"), Ok(number @ 1..4000)) => roman(number).to_uppercase(),
        _ => number.to_string(),
    };
    format!("{marker}. ")
}

fn letters(mut number: usize, first: u8) -> String {
    let mut out = Vec::new();
    while number > 0 {
        number -= 1;
        out.push(char::from(first + u8::try_from(number % 26).unwrap_or(0)));
        number /= 26;
    }
    out.iter().rev().collect()
}

fn roman(mut number: usize) -> String {
    const NUMERALS: [(usize, &str); 13] = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut out = String::new();
    for (value, numeral) in NUMERALS {
        while number >= value {
            out.push_str(numeral);
            number -= value;
        }
    }
    out
}

impl Flat {
    /// Adds a paragraph.
    fn add(&mut self, block: Block, inlines: &[Inline]) {
        if !self.blocks.is_empty() {
            self.text.push('\n');
        }
        self.blocks.push(block);
        self.add_inlines(inlines);
    }

    /// Goes on with the paragraph above on a line of its own.
    fn add_below(&mut self, inlines: &[Inline]) {
        self.break_line();
        self.add_inlines(inlines);
    }

    fn break_line(&mut self) {
        self.text.push('\n');
        self.soft.extend(u32::try_from(self.blocks.len()));
        self.blocks
            .push(self.blocks.last().copied().unwrap_or_default());
    }

    fn add_inlines(&mut self, inlines: &[Inline]) {
        for inline in inlines {
            let start = self.text.len();
            match &inline.leaf {
                Leaf::Text(text) => self.text.push_str(text),
                Leaf::Break => self.break_line(),
                Leaf::Variable(expression) => {
                    let label = one_line(&variable_label(expression));
                    self.text.push_str(&label);
                    self.marks.push(MarkRange::new(
                        start..self.text.len(),
                        Mark::Pill(variable_pill(expression)),
                    ));
                }
                Leaf::Image { src, name } => {
                    self.text.push_str(&one_line(&image_label(name)));
                    self.marks.push(MarkRange::new(
                        start..self.text.len(),
                        Mark::Pill(src.clone()),
                    ));
                }
            }
            for mark in inline.marks.nested() {
                let mark = match mark {
                    MarkKind::Link(link) => Mark::Link(link.href),
                    MarkKind::Bold => Mark::Bold,
                    MarkKind::Code => Mark::Code,
                    MarkKind::Italic => Mark::Italic,
                    MarkKind::Strike => Mark::Strike,
                    MarkKind::Underline => Mark::Underline,
                };
                // Neighbours with the same mark are one range, as the edit keeps them.
                match self.marks.iter_mut().rev().find(|range| range.mark == mark) {
                    Some(range) if range.end == start => range.end = self.text.len(),
                    _ => self
                        .marks
                        .push(MarkRange::new(start..self.text.len(), mark)),
                }
            }
        }
    }

    fn add_list(&mut self, list: &List, level: u8) {
        for (at, item) in list.items.iter().enumerate() {
            let mut children = item.iter();
            let first: &[Inline] = match children.next() {
                Some(Node::Paragraph(inlines)) => inlines,
                _ => &[],
            };
            if list.has_plain_markers() {
                let block = if list.ordered {
                    Block::Numbered(level)
                } else {
                    Block::Bullet(level)
                };
                self.add(block, first);
            } else {
                // The editor would number it from 1. The number is part of what was written, so
                // it stays as text.
                let marker = [&[plain(&written_marker(list, at))], first].concat();
                if level == 0 {
                    self.add(Block::Paragraph, &marker)
                } else {
                    self.add_below(&marker)
                }
            }
            let inside = if list.has_plain_markers() {
                (level + 1).min(MAX_LIST_LEVEL)
            } else {
                level
            };
            for child in children {
                match child {
                    Node::List(list) => self.add_list(list, inside),
                    Node::Rule => self.add(Block::Rule, &[]),
                    child => self.add_all_below(child),
                }
            }
        }
    }

    /// Goes on with the paragraph above with everything in `node`.
    fn add_all_below(&mut self, node: &Node) {
        match node {
            Node::Paragraph(inlines) => self.add_below(inlines),
            Node::Quote(children) => children.iter().for_each(|child| self.add_all_below(child)),
            Node::Code { text, .. } => text
                .split('\n')
                .for_each(|line| self.add_below(&[plain(line)])),
            Node::List(list) => {
                for (at, item) in list.items.iter().enumerate() {
                    self.add_below(&[plain(&written_marker(list, at))]);
                    let mut children = item.iter();
                    if let Some(Node::Paragraph(inlines)) = children.next() {
                        self.add_inlines(inlines);
                    }
                    children.for_each(|child| self.add_all_below(child));
                }
            }
            Node::Rule => {}
        }
    }

    /// Adds a quote. What it holds stays marked as quoted before anything else about it does, or
    /// it would read as the writer's own words.
    fn add_quote(&mut self, children: &[Node], depth: usize) {
        for child in children {
            match child {
                Node::Paragraph(inlines) => self.add(Block::Quote, inlines),
                Node::Quote(children) => self.add_quote(children, depth),
                Node::Code { text, .. } => {
                    let mut lines = text.split('\n');
                    self.add(Block::Quote, &[plain(lines.next().unwrap_or_default())]);
                    lines.for_each(|line| self.add_below(&[plain(line)]));
                }
                Node::List(list) => {
                    for (at, item) in list.items.iter().enumerate() {
                        // No-break spaces, because HTML drops the others at the start of a line.
                        let marker = "\u{a0}\u{a0}".repeat(depth) + &written_marker(list, at);
                        self.add(Block::Quote, &[plain(&marker)]);
                        let mut children = item.as_slice();
                        if let [Node::Paragraph(inlines), rest @ ..] = children {
                            self.add_inlines(inlines);
                            children = rest;
                        }
                        self.add_quote(children, depth + 1);
                    }
                }
                Node::Rule => self.add(Block::Rule, &[]),
            }
        }
    }
}

/// What a chip's label looks like in the text, where a line break would end the line.
fn one_line(label: &str) -> String {
    label.replace(|c: char| c.is_control(), " ")
}

pub(crate) fn build(flat: &Flat) -> Vec<Node> {
    let mut out = Vec::new();
    let mut lists: Vec<List> = Vec::new();
    for paragraph in flat.paragraphs() {
        let line = paragraph.lines.start;
        if let Some(level) = paragraph.block.list_level() {
            let ordered = matches!(paragraph.block, Block::Numbered(_));
            // An item can only be one level deeper than the one above it.
            let level = usize::from(level).min(lists.len());
            close_lists(&mut out, &mut lists, level + 1);
            if lists.get(level).is_some_and(|list| list.ordered != ordered) {
                close_lists(&mut out, &mut lists, level);
            }
            if lists.len() == level {
                lists.push(List::new(ordered));
            }
            if let Some(list) = lists.last_mut() {
                list.items
                    .push(vec![Node::Paragraph(read_inlines(flat, paragraph.range))]);
            }
            continue;
        }
        close_lists(&mut out, &mut lists, 0);
        match paragraph.block {
            Block::Quote => {
                let inside = Node::Paragraph(read_inlines(flat, paragraph.range));
                match out.last_mut() {
                    Some(Node::Quote(children)) => children.push(inside),
                    _ => out.push(Node::Quote(vec![inside])),
                }
            }
            Block::Code => {
                let text = &flat.text[paragraph.range];
                match out.last_mut() {
                    Some(Node::Code { text: above, .. }) if line > 0 => {
                        above.push('\n');
                        above.push_str(text);
                    }
                    _ => out.push(Node::Code {
                        language: None,
                        text: text.to_owned(),
                    }),
                }
            }
            Block::Rule => out.push(Node::Rule),
            _ => out.push(Node::Paragraph(read_inlines(flat, paragraph.range))),
        }
    }
    close_lists(&mut out, &mut lists, 0);
    out
}

/// Closes the innermost lists until `keep` are open, each going into the item it is nested in.
fn close_lists(out: &mut Vec<Node>, lists: &mut Vec<List>, keep: usize) {
    while lists.len() > keep {
        let Some(list) = lists.pop() else { return };
        match lists.last_mut().and_then(|parent| parent.items.last_mut()) {
            Some(item) => item.push(Node::List(list)),
            None => out.push(Node::List(list)),
        }
    }
}

fn read_inlines(flat: &Flat, range: std::ops::Range<usize>) -> Vec<Inline> {
    let marks: Vec<&MarkRange> = flat
        .marks
        .iter()
        .filter(|mark| mark.start < range.end && mark.end > range.start)
        .collect();
    let mut cuts = vec![range.start, range.end];
    cuts.extend(
        marks
            .iter()
            .flat_map(|mark| [mark.start, mark.end])
            .filter(|cut| range.contains(cut)),
    );
    for (at, _) in flat.text[range.clone()].match_indices('\n') {
        cuts.extend([range.start + at, range.start + at + 1]);
    }
    cuts.sort_unstable();
    cuts.dedup();

    let mut out = Vec::new();
    let mut from = range.start;
    for cut in cuts.windows(2) {
        let (start, end) = (cut[0], cut[1]);
        // The rest of an object that was read as a whole.
        if start < from {
            continue;
        }
        from = end;
        let here = || {
            marks
                .iter()
                .filter(|mark| mark.start <= start && mark.end >= end)
        };
        let text = &flat.text[start..end];
        let mut leaf = if text == "\n" {
            Leaf::Break
        } else {
            Leaf::Text(text.to_owned())
        };
        let mut inline_marks = Marks::default();
        for mark in here() {
            inline_marks = match &mark.mark {
                Mark::Bold => inline_marks.with(MarkKind::Bold),
                Mark::Italic => inline_marks.with(MarkKind::Italic),
                Mark::Underline => inline_marks.with(MarkKind::Underline),
                Mark::Strike => inline_marks.with(MarkKind::Strike),
                Mark::Code => inline_marks.with(MarkKind::Code),
                Mark::Link(href) => inline_marks.with(MarkKind::Link(Link::to(href.clone()))),
                Mark::Pill(id) => {
                    from = mark.end;
                    leaf = read_pill(id, &flat.text[mark.range()]);
                    inline_marks
                }
                _ => inline_marks,
            };
        }
        push_inline(
            &mut out,
            Inline {
                leaf,
                marks: inline_marks,
            },
        );
    }
    out
}

fn read_pill(id: &str, label: &str) -> Leaf {
    if let Some(expression) = id.strip_prefix(VARIABLE) {
        return Leaf::Variable(expression.to_owned());
    }
    if id.starts_with(IMAGE) {
        let name = label
            .strip_prefix("[Image: ")
            .and_then(|name| name.strip_suffix(']'))
            .unwrap_or(label);
        return Leaf::Image {
            src: id.to_owned(),
            name: name.to_owned(),
        };
    }
    Leaf::Text(label.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::html::{parse, to_html};

    /// What an edited document gives where lines hold less than Tiptap does: the name of the
    /// fixture, our HTML, and why it differs.
    #[rustfmt::skip]
    const DIFFERENT: &[(&str, &str, &str)] = &[
        ("five levels", "<ul><li><p>1</p><ul><li><p>2</p><ul><li><p>3</p><ul><li><p>4</p></li><li><p>5</p></li></ul></li></ul></li></ul></li></ul>", "Rune nests lists four deep"),
        ("numbered from 3", "<p>3. a</p>", "Rune numbers from 1, so the number is written out"),
        ("numbered lettered", "<p>a. a</p>", "Rune numbers in digits, so the letter is written out"),
        ("two bullet lists", "<ul><li><p>a</p></li><li><p>b</p></li></ul>", "lists that touch look like one and become one"),
        ("two paragraphs in item", "<ul><li><p>a<br>b</p></li></ul>", "an item is one paragraph, the next goes on a new line of it"),
        ("quote in item", "<ul><li><p>a<br>q</p></li></ul>", "an item is one paragraph, the next goes on a new line of it"),
        ("code in item", "<ul><li><p>a<br>x</p></li></ul>", "an item is one paragraph, the next goes on a new line of it"),
        ("paragraph after nested list", "<ul><li><p>a</p><ul><li><p>b<br>c</p></li></ul></li></ul>", "text goes on in the last item above it"),
        ("item without paragraph then list", "<ul><li><p></p></li><li><p>b</p></li></ul>", "lists that touch look like one and become one"),
        ("two quotes", "<blockquote><p>a</p><p>b</p></blockquote>", "quotes that touch look like one and become one"),
        ("nested quotes", "<blockquote><p>a</p><p>b</p></blockquote>", "quotes are one level deep"),
        ("list in quote", "<blockquote><p>a</p><p>• b</p></blockquote>", "quotes hold paragraphs, so the bullet is written out"),
        ("code in quote", "<blockquote><p>x</p></blockquote>", "quotes hold paragraphs"),
        ("rule in quote", "<blockquote><p>a</p></blockquote><hr><blockquote><p>b</p></blockquote>", "a rule splits the quote"),
        ("code block with language", "<pre><code>x</code></pre>", "the editor has no language to show"),
        ("two code blocks", "<pre><code>a\nb</code></pre>", "code blocks that touch look like one and become one"),
        ("link with own target", "<p><a target=\"_blank\" rel=\"noopener noreferrer nofollow\" href=\"https://a.b/\">l</a></p>", "a link has an address and nothing else"),
        ("paragraph in item with text after", "<ul><li><p>a<br>b</p></li></ul>", "an item is one paragraph, the next goes on a new line of it"),
    ];

    #[test]
    fn lines_hold_what_tiptap_holds() {
        let cases: Vec<serde_json::Value> =
            match serde_json::from_str(include_str!("../tests/fixtures/loaded.json")) {
                Ok(cases) => cases,
                Err(error) => panic!("{error}"),
            };
        let mut seen = 0;
        for case in &cases {
            let (name, html) = (
                case["name"].as_str().unwrap_or_default(),
                case["html"].as_str().unwrap_or_default(),
            );
            let different = DIFFERENT.iter().find(|(other, ..)| *other == name);
            seen += usize::from(different.is_some());
            let want = different.map_or(html, |(_, html, _)| html);
            let nodes = parse(case["input"].as_str().unwrap_or_default());
            assert_eq!(to_html(&build(&flatten(&nodes))), want, "{name}");
        }
        assert_eq!(seen, DIFFERENT.len());
    }
}
