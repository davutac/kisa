//! Moving list items in and out with everything nested in them.

use std::ops::Range;

use rune::{Block, MAX_LIST_LEVEL};

use crate::flat::{Flat, Paragraph};

/// The paragraphs of the items a selection covers, nested ones included, and their shared level.
/// `None` when the selection isn't inside one list.
fn covered_items(paragraphs: &[Paragraph], from: usize, to: usize) -> Option<(Range<usize>, u8)> {
    let covers = |paragraph: &Paragraph| paragraph.range.start <= to && from <= paragraph.range.end;
    let mut start = paragraphs.iter().position(covers)?;
    let last = paragraphs.iter().rposition(covers)?;
    let levels: Option<Vec<u8>> = paragraphs[start..=last]
        .iter()
        .map(|paragraph| paragraph.block.list_level())
        .collect();
    let level = levels?.into_iter().min()?;
    // A selection that starts deeper starts inside an item of the shared level.
    while paragraphs[start].block.list_level()? > level {
        start = start.checked_sub(1)?;
    }
    let nested = paragraphs[last + 1..]
        .iter()
        .take_while(|paragraph| {
            paragraph
                .block
                .list_level()
                .is_some_and(|other| other > level)
        })
        .count();
    Some((start..last + 1 + nested, level))
}

fn move_items(flat: &mut Flat, items: &[Paragraph], change: impl Fn(Block, u8) -> Block) {
    for item in items {
        if let Some(level) = item.block.list_level() {
            flat.set_block(item.lines.clone(), change(item.block, level));
        }
    }
}

/// Nests the selected items in the one above them. The first item of a list has none.
pub(crate) fn indent(flat: &mut Flat, from: usize, to: usize) -> bool {
    let paragraphs = flat.paragraphs();
    let Some((items, level)) = covered_items(&paragraphs, from, to) else {
        return false;
    };
    let kind = paragraphs[items.start].block;
    let has_item_above = paragraphs[..items.start]
        .iter()
        .rev()
        .take_while(|above| above.block.list_level().is_some_and(|other| other >= level))
        .find(|above| above.block.list_level() == Some(level))
        .is_some_and(|above| above.block.same_kind(kind));
    let is_deepest = paragraphs[items.clone()]
        .iter()
        .any(|item| item.block.list_level() == Some(MAX_LIST_LEVEL));
    if !has_item_above || is_deepest {
        return false;
    }
    move_items(flat, &paragraphs[items], |block, level| {
        block.with_level(level + 1)
    });
    true
}

/// Moves the selected items out by one level, and out of the list from the outermost one.
pub(crate) fn outdent(flat: &mut Flat, from: usize, to: usize) -> bool {
    let paragraphs = flat.paragraphs();
    let Some((items, level)) = covered_items(&paragraphs, from, to) else {
        return false;
    };
    // An item takes the kind of the list it moves into.
    let outer = paragraphs[..items.start]
        .iter()
        .rev()
        .find(|above| above.block.list_level().is_some_and(|other| other < level))
        .map(|above| above.block);
    move_items(flat, &paragraphs[items], |block, other| {
        match other.checked_sub(1) {
            None => Block::Paragraph,
            Some(_) if other == level => outer.unwrap_or(block).with_level(other - 1),
            Some(up) => block.with_level(up),
        }
    });
    true
}

/// Makes a list of the selected paragraphs, or takes them out of one that is already of this kind.
/// Items of the other kind take their whole list along.
pub(crate) fn toggle(flat: &mut Flat, from: usize, to: usize, kind: Block) {
    let paragraphs = flat.paragraphs();
    if let Some((items, level)) = covered_items(&paragraphs, from, to) {
        if paragraphs[items.start].block.same_kind(kind) {
            outdent(flat, from, to);
            return;
        }
        let same_list = |paragraph: &&Paragraph| {
            paragraph
                .block
                .list_level()
                .is_some_and(|other| other >= level)
        };
        let is_sibling = |paragraph: &&Paragraph| {
            paragraph.block.list_level() == Some(level) && !paragraph.block.same_kind(kind)
        };
        let above = paragraphs[..items.start].iter().rev().take_while(same_list);
        let below = paragraphs[items.start..].iter().take_while(same_list);
        let list: Vec<Paragraph> = above.chain(below).filter(is_sibling).cloned().collect();
        for item in list {
            flat.set_block(item.lines, kind.with_level(level));
        }
        return;
    }
    for (lines, block) in textblocks(flat, from, to) {
        if block == Block::Rule || block.list_level().is_some() && block.same_kind(kind) {
            continue;
        }
        // The lines of a code block are one paragraph, so they become one item.
        if block == Block::Code {
            flat.set_soft(lines.start + 1..lines.end, true);
        }
        flat.set_block(lines, kind.with_level(block.list_level().unwrap_or(0)));
    }
}

/// The selected paragraphs, with a code block counted as one of them.
pub(crate) fn textblocks(flat: &Flat, from: usize, to: usize) -> Vec<(Range<usize>, Block)> {
    let mut out: Vec<(Range<usize>, Block, bool)> = Vec::new();
    for paragraph in flat.paragraphs() {
        let covered = paragraph.range.start <= to && from <= paragraph.range.end;
        match out.last_mut() {
            Some((lines, Block::Code, any)) if paragraph.block == Block::Code => {
                lines.end = paragraph.lines.end;
                *any |= covered;
            }
            _ => out.push((paragraph.lines, paragraph.block, covered)),
        }
    }
    out.into_iter()
        .filter(|(_, _, covered)| *covered)
        .map(|(lines, block, _)| (lines, block))
        .collect()
}
