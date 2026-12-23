//! Pasting: text and HTML from anywhere, brought down to what a message can hold.

use std::ops::Range;

use rune::{Block, MAX_LIST_LEVEL, Mark, MarkRange};

use crate::doc::ComposerDoc;
use crate::flat::Flat;
use crate::flatten::flatten;
use crate::html::parse;
use crate::link::{link_from, links_in};
use crate::plain_text::to_text;
use crate::tree::Node;
use crate::typing::{
    MARKS, make_variable, paragraph_at, readable, unwrap_delimiters, variables_in,
};

/// ProseMirror's mark on HTML that was copied out of an editor. Asterisks in it were left as they
/// are on purpose, so the rules don't run again.
const FROM_EDITOR: &str = "data-pm-slice";

/// HTML for the clipboard, marked as an editor's, with how deep its two ends are cut.
pub(crate) fn as_copied(html: &str, nodes: &[Node]) -> String {
    fn depth(node: Option<&Node>, last: bool) -> usize {
        let pick = |nodes: &[Node]| {
            if last {
                depth(nodes.last(), last)
            } else {
                depth(nodes.first(), last)
            }
        };
        match node {
            Some(Node::Paragraph(_) | Node::Code { .. }) => 1,
            Some(Node::Quote(children)) => 1 + pick(children),
            Some(Node::List(list)) => {
                2 + if last {
                    list.items.last()
                } else {
                    list.items.first()
                }
                .map_or(0, |item| pick(item))
            }
            Some(Node::Rule) | None => 0,
        }
    }
    let Some(end) = html.find('>') else {
        return html.to_owned();
    };
    let (start, last) = (depth(nodes.first(), false), depth(nodes.last(), true));
    format!(
        "{} {FROM_EDITOR}=\"{start} {last} []\"{}",
        &html[..end],
        &html[end..]
    )
}

impl ComposerDoc {
    /// Pastes what the clipboard holds in place of the selection, as one undo step. HTML goes
    /// through the same parser as stored messages, so scripts, styles, remote images and unsafe
    /// links never get in.
    pub fn paste(&mut self, html: Option<&str>, text: &str) {
        self.after_rule = None;
        let (from, to) = self.edit.range();
        let mut flat = Flat::of(&self.edit);
        let nodes = html.filter(|html| !html.trim().is_empty()).map(parse);
        if flat.is_code(flat.line_at(from)) {
            let text = match &nodes {
                Some(nodes) if text.is_empty() => to_text(nodes),
                _ => text.to_owned(),
            };
            self.paste_code(flat, from..to, &text);
            return;
        }
        let fragment = match &nodes {
            Some(nodes) if nodes.is_empty() => return,
            Some(nodes) => flatten(nodes),
            None if text.is_empty() => return,
            None => self.plain_fragment(text),
        };
        if from != to
            && let Some(href) = link_from(&fragment.text)
        {
            flat.mark(from..to, Mark::Link(href));
            self.put(flat, to..to, None);
            return;
        }
        let is_from_editor = html.is_some_and(|html| html.contains(FROM_EDITOR));
        if from != to {
            flat.splice(
                from..to,
                &Flat {
                    blocks: vec![Block::Paragraph],
                    ..Flat::default()
                },
            );
        }
        let mut pasted = place(&mut flat, from, fragment);
        if !is_from_editor {
            follow_rules(&mut flat, &mut pasted, self.has_variables);
        }
        // Nothing can be typed on a rule.
        let is_on_rule = flat.blocks[flat.line_at(pasted.end)] == Block::Rule;
        let caret = pasted.end + usize::from(is_on_rule);
        self.put(flat, caret..caret, None);
    }

    fn paste_code(&mut self, mut flat: Flat, range: Range<usize>, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let caret = range.start + text.len();
        let blocks = vec![Block::Code; text.matches('\n').count() + 1];
        flat.splice(
            range,
            &Flat {
                text,
                blocks,
                ..Flat::default()
            },
        );
        self.put(flat, caret..caret, None);
    }

    /// Plain text goes on in the marks at the caret. Any run of line breaks starts one paragraph.
    fn plain_fragment(&self, text: &str) -> Flat {
        let mut joined = String::with_capacity(text.len());
        for c in text.chars().map(|c| if c == '\r' { '\n' } else { c }) {
            if c != '\n' || !joined.ends_with('\n') {
                joined.push(c);
            }
        }
        let range = 0..joined.len();
        let marks = if range.is_empty() {
            Vec::new()
        } else {
            self.marks_here()
        };
        Flat {
            blocks: vec![Block::Paragraph; joined.matches('\n').count() + 1],
            marks: marks
                .into_iter()
                .map(|mark| MarkRange::new(range.clone(), mark))
                .collect(),
            text: joined,
            soft: Vec::new(),
        }
    }
}

/// Puts a fragment in at the caret and gives the range it takes up.
fn place(flat: &mut Flat, caret: usize, mut fragment: Flat) -> Range<usize> {
    let line = flat.line_at(caret);
    let target = flat.blocks[line];
    let Some(paragraph) = paragraph_at(flat, caret) else {
        return caret..caret;
    };
    let has_text_before = caret > paragraph.range.start;
    let has_text_after = caret < paragraph.range.end;

    // One quote pasted into text is a quotation of its text, not a quote inside it.
    let joins_text = has_text_before || has_text_after || target != Block::Paragraph;
    if joins_text && fragment.blocks.iter().all(|block| *block == Block::Quote) {
        fragment.blocks.fill(Block::Paragraph);
    }
    if joins_text {
        code_to_text(&mut fragment);
    }
    // Text can't go on in a rule.
    if (has_text_before || target != Block::Paragraph)
        && fragment.blocks.first() == Some(&Block::Rule)
    {
        fragment.text.insert(0, '\n');
        fragment.blocks.insert(0, Block::Paragraph);
        fragment.soft.iter_mut().for_each(|line| *line += 1);
        for mark in &mut fragment.marks {
            mark.start += 1;
            mark.end += 1;
        }
    }
    if has_text_after && fragment.blocks.last() == Some(&Block::Rule) {
        fragment.text.push('\n');
        fragment.blocks.push(if target.list_level().is_some() {
            Block::Paragraph
        } else {
            target
        });
    }

    let first = fragment.blocks[0];
    if let Some(level) = target.list_level() {
        into_item(&mut fragment, target, level);
    } else if target == Block::Quote {
        fragment
            .blocks
            .iter_mut()
            .filter(|block| **block == Block::Paragraph)
            .for_each(|block| *block = Block::Quote);
    }
    flat.splice(caret..caret, &fragment);
    if target == Block::Paragraph && !has_text_before {
        let end = (line + 1..flat.blocks.len())
            .find(|&line| !flat.is_soft(line))
            .unwrap_or(flat.blocks.len());
        flat.set_block(line..end, first);
    }
    caret..caret + fragment.text.len()
}

fn code_to_text(fragment: &mut Flat) {
    for line in 0..fragment.blocks.len() {
        if fragment.is_code(line) {
            let goes_on = line > 0 && fragment.is_code(line - 1);
            fragment.set_soft(line..line + 1, goes_on);
        }
    }
    fragment
        .blocks
        .iter_mut()
        .filter(|block| **block == Block::Code)
        .for_each(|block| *block = Block::Paragraph);
}

/// Fits pasted lines into a list: items go on with the list, other paragraphs with the item.
fn into_item(fragment: &mut Flat, target: Block, level: u8) {
    let starts_with_item = fragment.blocks[0].list_level().is_some();
    let mut item = target;
    for line in 0..fragment.blocks.len() {
        let block = fragment.blocks[line];
        if block == Block::Rule {
            continue;
        }
        if line > 0 && !fragment.is_soft(line) {
            match block.list_level() {
                Some(0) if starts_with_item => item = target,
                Some(inside) => {
                    let inside = level + inside + u8::from(!starts_with_item);
                    item = block.with_level(inside.min(MAX_LIST_LEVEL));
                }
                // A paragraph after a rule can't go on with the item before it.
                None if fragment.blocks[line - 1] == Block::Rule => item = Block::Paragraph,
                None => fragment.set_soft(line..line + 1, true),
            }
        }
        fragment.blocks[line] = item;
    }
}

/// Runs the rules that typing has over pasted text.
fn follow_rules(flat: &mut Flat, pasted: &mut Range<usize>, has_variables: bool) {
    for (delimiter, mark) in MARKS {
        let mut at = pasted.start;
        while let Some(part) = next_part(flat, at, pasted.end) {
            at = part.end + 1;
            let mut from = part.start;
            let mut end = part.end;
            while let Some(found) = marked_in(&readable(flat, from..end), delimiter) {
                let found = from + found.start..from + found.end;
                if flat.has_inline_code(&found) {
                    from = found.end;
                    continue;
                }
                from = unwrap_delimiters(flat, &found, delimiter.len(), mark.clone());
                let removed = 2 * delimiter.len();
                end -= removed;
                at -= removed;
                pasted.end -= removed;
            }
        }
    }
    let mut at = pasted.start;
    while let Some(part) = next_part(flat, at, pasted.end) {
        at = part.end + 1;
        if has_variables {
            for found in variables_in(&readable(flat, part.clone())) {
                let found = part.start + found.start..part.start + found.end;
                if !flat.has_inline_code(&found) {
                    make_variable(flat, found);
                }
            }
        }
        for found in links_in(&readable(flat, part.clone())) {
            let range = part.start + found.start..part.start + found.end;
            if !flat.has_inline_code(&range) {
                flat.mark(range, Mark::Link(found.href));
            }
        }
    }
}

/// The next pasted part of a paragraph from `at` on. Code blocks are left alone.
fn next_part(flat: &Flat, at: usize, end: usize) -> Option<Range<usize>> {
    flat.paragraphs()
        .into_iter()
        .filter(|paragraph| paragraph.block != Block::Code)
        .map(|paragraph| paragraph.range.start.max(at)..paragraph.range.end.min(end))
        .find(|part| part.start < part.end)
}

/// The first text in delimiters, wherever it is in `text`.
fn marked_in(text: &str, delimiter: &str) -> Option<Range<usize>> {
    let sign = delimiter.chars().next()?;
    let mut at = 0;
    while let Some(found) = text[at..].find(delimiter) {
        let start = at + found;
        at = start + sign.len_utf8();
        let content_start = start + delimiter.len();
        let length = text[content_start..].find(sign)?;
        let content = &text[content_start..content_start + length];
        let content_end = content_start + length;
        if content.is_empty() || !text[content_end..].starts_with(delimiter) {
            continue;
        }
        let end = content_end + delimiter.len();
        let (before, after) = (text[..start].chars().next_back(), &text[end..]);
        let stands_alone = if sign == '`' {
            before != Some('`') && !after.starts_with('`')
        } else {
            let gap = after.trim_start();
            before.is_none_or(char::is_whitespace)
                && !content.chars().all(char::is_whitespace)
                && (gap.len() == after.len() || !gap.starts_with(delimiter))
        };
        if stands_alone {
            return Some(start..end);
        }
    }
    None
}
