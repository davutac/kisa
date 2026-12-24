//! What the toolbar and the shortcuts do to the document, and what the toolbar shows about it.

use std::ops::Range;

use rune::{Block, Mark};

use crate::doc::ComposerDoc;
use crate::flat::Flat;
use crate::flatten::variable_pill;
use crate::link::{LinkError, normalize_href};
use crate::lists::{self, textblocks};
use crate::tree::{image_label, variable_label};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Command {
    Bold,
    Italic,
    Underline,
    Strike,
    Code,
    BulletList,
    NumberedList,
    Quote,
    CodeBlock,
    Rule,
    /// Turns what is selected back into plain paragraphs.
    Paragraph,
    Undo,
    Redo,
}

/// What the toolbar shows as pressed or possible.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ToolbarState {
    pub can_undo: bool,
    pub can_redo: bool,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub code: bool,
    pub link: bool,
    pub bullet_list: bool,
    pub numbered_list: bool,
    pub quote: bool,
    pub code_block: bool,
}

impl ToolbarState {
    /// Whether the button for a command is drawn pressed.
    pub fn is_active(&self, command: Command) -> bool {
        match command {
            Command::Bold => self.bold,
            Command::Italic => self.italic,
            Command::Underline => self.underline,
            Command::Strike => self.strike,
            Command::Code => self.code,
            Command::BulletList => self.bullet_list,
            Command::NumberedList => self.numbered_list,
            Command::Quote => self.quote,
            Command::CodeBlock => self.code_block,
            Command::Rule | Command::Paragraph | Command::Undo | Command::Redo => false,
        }
    }
}

impl ComposerDoc {
    pub fn run(&mut self, command: Command) {
        self.after_rule = None;
        match command {
            Command::Bold => self.toggle_mark(Mark::Bold),
            Command::Italic => self.toggle_mark(Mark::Italic),
            Command::Underline => self.toggle_mark(Mark::Underline),
            Command::Strike => self.toggle_mark(Mark::Strike),
            Command::Code => self.toggle_mark(Mark::Code),
            Command::BulletList => {
                self.change_blocks(|flat, from, to| lists::toggle(flat, from, to, Block::Bullet(0)))
            }
            Command::NumberedList => {
                self.change_blocks(|flat, from, to| {
                    lists::toggle(flat, from, to, Block::Numbered(0))
                });
            }
            Command::Quote => self.change_blocks(toggle_quote),
            Command::CodeBlock => self.change_blocks(toggle_code_block),
            Command::Paragraph => self.change_blocks(make_paragraphs),
            Command::Rule => self.insert_rule(),
            Command::Undo => self.undo(),
            Command::Redo => self.redo(),
        }
    }

    pub fn toolbar(&self) -> ToolbarState {
        let (can_undo, can_redo) = self.edit.history_len();
        let flat = Flat::of(&self.edit);
        let (from, to) = self.edit.range();
        let marks = self.marks_here();
        let has = |mark: &Mark| {
            if from == to {
                marks.iter().any(|here| here.same_kind(mark))
            } else {
                covers(&flat, from..to, mark)
            }
        };
        let blocks: Vec<Block> = textblocks(&flat, from, to)
            .into_iter()
            .map(|(_, block)| block)
            .collect();
        let all = |is: fn(&Block) -> bool| !blocks.is_empty() && blocks.iter().all(is);
        // An item nested in another list is inside both.
        let inside = |ordered: bool| {
            let line = flat.line_at(from);
            let mut level = u8::MAX;
            blocks.iter().all(|block| block.list_level().is_some())
                && (0..=line)
                    .rev()
                    .map_while(|line| {
                        flat.blocks[line]
                            .list_level()
                            .map(|at| (flat.blocks[line], at))
                    })
                    .any(|(block, at)| {
                        let is_ancestor = at < level;
                        level = level.min(at);
                        is_ancestor && matches!(block, Block::Numbered(_)) == ordered
                    })
        };
        ToolbarState {
            can_undo: can_undo > 0,
            can_redo: can_redo > 0,
            bold: has(&Mark::Bold),
            italic: has(&Mark::Italic),
            underline: has(&Mark::Underline),
            strike: has(&Mark::Strike),
            code: has(&Mark::Code),
            link: has(&Mark::Link(String::new())),
            bullet_list: inside(false),
            numbered_list: inside(true),
            quote: all(|block| *block == Block::Quote),
            code_block: all(|block| *block == Block::Code),
        }
    }

    /// The marks text typed at the caret gets. At the start of a paragraph those are the ones of
    /// the text after it, which Rune alone doesn't do.
    pub(crate) fn marks_here(&self) -> Vec<Mark> {
        let (from, to) = self.edit.range();
        let marks = self.edit.active_marks();
        if !marks.is_empty() || from != to || self.has_typing_style() {
            return marks;
        }
        let line = self.edit.line_of_byte(from);
        let is_soft = u32::try_from(line)
            .is_ok_and(|line| self.edit.soft_breaks().binary_search(&line).is_ok());
        let range = self.edit.line_range(line);
        if is_soft || range.start != from || range.is_empty() {
            return marks;
        }
        self.edit
            .marks()
            .iter()
            .filter(|mark| {
                mark.start <= from && mark.end > from && !matches!(mark.mark, Mark::Pill(_))
            })
            .map(|mark| mark.mark.clone())
            .collect()
    }

    fn toggle_mark(&mut self, mark: Mark) {
        let (from, to) = self.edit.range();
        if from == to {
            let mut marks = self.marks_here();
            if let Some(at) = marks.iter().position(|here| *here == mark) {
                marks.remove(at);
            } else if mark == Mark::Code {
                marks = vec![mark];
            } else if !marks.contains(&Mark::Code) {
                marks.push(mark);
            }
            self.type_with(&marks);
            return;
        }
        let mut flat = Flat::of(&self.edit);
        if covers(&flat, from..to, &mark) {
            flat.unmark(from..to, |other| *other == mark);
        } else {
            flat.mark(from..to, mark);
        }
        self.put_selected(flat);
    }

    fn put_selected(&mut self, flat: Flat) {
        let (anchor, focus) = (self.edit.anchor, self.edit.focus);
        self.put(flat, anchor..focus, None);
    }

    fn change_blocks(&mut self, change: impl FnOnce(&mut Flat, usize, usize)) {
        let marks = self.marks_here();
        let (from, to) = self.edit.range();
        let mut flat = Flat::of(&self.edit);
        change(&mut flat, from, to);
        self.put_selected(flat);
        if from == to {
            self.type_with(&marks);
        }
    }

    /// Puts a rule at the caret and the caret after it.
    fn insert_rule(&mut self) {
        let (from, to) = self.edit.range();
        let mut flat = Flat::of(&self.edit);
        flat.splice(
            from..to,
            &Flat {
                blocks: vec![Block::Paragraph],
                ..Flat::default()
            },
        );
        let Some(paragraph) = flat
            .paragraphs()
            .into_iter()
            .find(|p| p.range.start <= from && from <= p.range.end)
        else {
            return;
        };
        let block = paragraph.block;
        let (at_start, at_end) = (from == paragraph.range.start, from == paragraph.range.end);
        let line = flat.line_at(from);
        // The line after the rule: the rest of this one, the one below it, or a new one.
        let has_line_below = flat
            .blocks
            .get(line + 1)
            .is_some_and(|below| *below != Block::Rule);
        let below = if at_end { Block::Paragraph } else { block };
        let rule = |blocks: &[Block]| Flat {
            text: "\n".repeat(blocks.len() - 1),
            blocks: blocks.to_vec(),
            ..Flat::default()
        };
        let caret = match (at_start && block == Block::Paragraph, at_end) {
            (true, true) if has_line_below => {
                flat.set_block(line..line + 1, Block::Rule);
                from + 1
            }
            (true, _) => {
                flat.splice(from..from, &rule(&[block, below]));
                flat.set_block(line..line + 1, Block::Rule);
                from + 1
            }
            (false, true) if has_line_below => {
                flat.splice(from..from, &rule(&[block, Block::Rule]));
                from + 2
            }
            (false, _) => {
                flat.splice(from..from, &rule(&[block, Block::Rule, below]));
                from + 2
            }
        };
        self.put(flat, caret..caret, None);
    }

    /// The address of the link at the caret or the start of the selection, for the link editor.
    pub fn link_href(&self) -> Option<&str> {
        let (from, to) = self.edit.range();
        self.link_around(from, to)
            .and_then(|(_, href)| href)
            .or_else(|| self.edit.active_link())
    }

    /// The whole link around a selection, which has to be inside it.
    fn link_around(&self, from: usize, to: usize) -> Option<(Range<usize>, Option<&str>)> {
        let holds = |start: usize, end: usize| start <= from && to <= end;
        let links = || {
            self.edit
                .marks()
                .iter()
                .filter(|mark| matches!(mark.mark, Mark::Link(_)))
        };
        // At the seam of two links the one after the caret is meant.
        links()
            .find(|link| holds(link.start, link.end) && link.end > from)
            .or_else(|| links().find(|link| holds(link.start, link.end)))
            .map(|link| (link.range(), link.mark.link_url()))
    }

    /// Applies what was typed into the link editor to the selection or to the link at the caret.
    /// With neither, the text typed next is linked.
    pub fn set_link(&mut self, typed: &str) -> Result<(), LinkError> {
        let link = Mark::Link(normalize_href(typed)?);
        self.after_rule = None;
        let (from, to) = self.edit.range();
        let range = self
            .link_around(from, to)
            .map_or(from..to, |(range, _)| range);
        if range.is_empty() {
            let mut marks = self.marks_here();
            if !marks.contains(&Mark::Code) {
                marks.push(link);
                self.type_with(&marks);
            }
            return Ok(());
        }
        let mut flat = Flat::of(&self.edit);
        flat.mark(range.clone(), link);
        self.put(flat, range, None);
        Ok(())
    }

    /// Takes the link off the selection, or off all of the link at the caret.
    pub fn remove_link(&mut self) {
        self.after_rule = None;
        let (from, to) = self.edit.range();
        let range = self
            .link_around(from, to)
            .map_or(from..to, |(range, _)| range);
        let mut flat = Flat::of(&self.edit);
        flat.unmark(range.clone(), |mark| matches!(mark, Mark::Link(_)));
        self.put(flat, range, None);
    }

    /// Puts a template variable in place of the selection.
    pub fn insert_variable(&mut self, expression: &str) {
        self.insert_chips(
            None,
            &[(variable_pill(expression), variable_label(expression))],
        );
    }

    /// Puts images that were attached with these content ids and names at a place in the text, or
    /// in place of the selection.
    pub fn insert_images(&mut self, at: Option<usize>, images: &[(String, String)]) {
        let chips: Vec<(String, String)> = images
            .iter()
            .map(|(id, name)| (format!("cid:{id}"), image_label(name)))
            .collect();
        self.insert_chips(at, &chips);
    }

    fn insert_chips(&mut self, at: Option<usize>, chips: &[(String, String)]) {
        if chips.is_empty() {
            return;
        }
        self.after_rule = None;
        let (from, to) = at.map_or(self.edit.range(), |at| (at, at));
        self.edit.undo_group(|edit| {
            edit.set_selection(from, to);
            for (id, label) in chips {
                edit.insert_pill(id.clone(), label);
            }
        });
        self.edited(None);
    }
}

/// Whether all the text of a range has a mark. Text that can't have it doesn't count.
fn covers(flat: &Flat, range: Range<usize>, mark: &Mark) -> bool {
    let mut any = false;
    let mut at = range.start;
    while at < range.end {
        let has = |mark: &Mark| {
            flat.marks
                .iter()
                .find(|other| other.mark.same_kind(mark) && other.start <= at && at < other.end)
        };
        let next = flat
            .marks
            .iter()
            .flat_map(|mark| [mark.start, mark.end])
            .chain(flat.text[at..].find('\n').map(|line| at + line.max(1)))
            .filter(|&cut| cut > at)
            .min()
            .unwrap_or(range.end)
            .min(range.end);
        let excluded = flat.text[at..next] == *"\n"
            || flat.is_code(flat.line_at(at))
            || (*mark != Mark::Code && has(&Mark::Code).is_some());
        if !excluded {
            if has(mark).is_none() {
                return false;
            }
            any = true;
        }
        at = next;
    }
    any
}

fn toggle_quote(flat: &mut Flat, from: usize, to: usize) {
    let blocks = textblocks(flat, from, to);
    let quoted = blocks.iter().all(|(_, block)| *block == Block::Quote);
    for (lines, block) in blocks {
        match block {
            Block::Quote if quoted => flat.set_block(lines, Block::Paragraph),
            Block::Paragraph => flat.set_block(lines, Block::Quote),
            _ => {}
        }
    }
}

fn toggle_code_block(flat: &mut Flat, from: usize, to: usize) {
    let blocks = textblocks(flat, from, to);
    if blocks.iter().all(|(_, block)| *block == Block::Code) {
        make_paragraphs(flat, from, to);
        return;
    }
    for (lines, block) in blocks {
        if block != Block::Rule {
            flat.set_soft(lines.clone(), false);
            strip_marks(flat, lines.clone());
            flat.set_block(lines, Block::Code);
        }
    }
}

/// Code has no marks. The chips stay as the text they show.
fn strip_marks(flat: &mut Flat, lines: Range<usize>) {
    let ranges = flat.lines();
    flat.unmark(ranges[lines.start].start..ranges[lines.end - 1].end, |_| {
        true
    });
}

fn make_paragraphs(flat: &mut Flat, from: usize, to: usize) {
    for (lines, block) in textblocks(flat, from, to) {
        match block {
            Block::Paragraph | Block::Rule => {}
            Block::Code => {
                flat.set_soft(lines.start + 1..lines.end, true);
                flat.set_block(lines, Block::Paragraph);
            }
            _ => flat.set_block(lines, Block::Paragraph),
        }
    }
}
