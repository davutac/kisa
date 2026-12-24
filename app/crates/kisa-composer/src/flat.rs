//! The document as Rune's `TextEdit` holds it: one text, a kind of block for every line, and marks
//! over byte ranges. Everything that changes a document works on this, then puts it back into the
//! edit in one step.

use std::ops::Range;

use rune::{Block, Mark, MarkRange, TextEdit};

/// Holds what someone wrote, so it doesn't implement `Debug`.
#[derive(Clone, PartialEq, Default)]
pub(crate) struct Flat {
    pub text: String,
    pub marks: Vec<MarkRange>,
    /// One for each line.
    pub blocks: Vec<Block>,
    /// The lines that go on with the paragraph above them, after a `<br>`. Sorted.
    pub soft: Vec<u32>,
}

/// A paragraph with the lines its breaks make.
#[derive(Clone, PartialEq)]
pub(crate) struct Paragraph {
    pub lines: Range<usize>,
    pub range: Range<usize>,
    pub block: Block,
}

impl Flat {
    pub fn of(edit: &TextEdit) -> Self {
        let mut blocks = edit.blocks().to_vec();
        blocks.resize(edit.text.matches('\n').count() + 1, Block::Paragraph);
        Self {
            text: edit.text.clone(),
            marks: edit.marks().to_vec(),
            blocks,
            soft: edit.soft_breaks().to_vec(),
        }
    }

    /// The byte ranges of the lines, without their line breaks.
    pub fn lines(&self) -> Vec<Range<usize>> {
        let mut start = 0;
        self.text
            .split('\n')
            .map(|line| {
                let range = start..start + line.len();
                start = range.end + 1;
                range
            })
            .collect()
    }

    pub fn is_soft(&self, line: usize) -> bool {
        u32::try_from(line).is_ok_and(|line| self.soft.binary_search(&line).is_ok())
    }

    pub fn line_at(&self, byte: usize) -> usize {
        self.text.as_bytes()[..byte]
            .iter()
            .filter(|&&b| b == b'\n')
            .count()
    }

    pub fn paragraphs(&self) -> Vec<Paragraph> {
        let mut out: Vec<Paragraph> = Vec::new();
        for (line, range) in self.lines().into_iter().enumerate() {
            match out.last_mut() {
                Some(paragraph) if self.is_soft(line) => {
                    paragraph.lines.end = line + 1;
                    paragraph.range.end = range.end;
                }
                _ => out.push(Paragraph {
                    lines: line..line + 1,
                    range,
                    block: self.blocks[line],
                }),
            }
        }
        out
    }

    pub fn set_block(&mut self, lines: Range<usize>, block: Block) {
        self.blocks[lines].fill(block);
    }

    /// Makes lines continue the one above them, or start paragraphs of their own.
    pub fn set_soft(&mut self, lines: Range<usize>, soft: bool) {
        let is_inside = |line: &u32| usize::try_from(*line).is_ok_and(|line| lines.contains(&line));
        self.soft.retain(|line| !is_inside(line));
        if soft {
            self.soft
                .extend(lines.clone().filter_map(|line| u32::try_from(line).ok()));
            self.soft.sort_unstable();
        }
    }

    /// Replaces `range` with `other`. The first line of `other` goes on with the line the range
    /// starts in and takes its block, and the text after the range goes on with the last line.
    pub fn splice(&mut self, range: Range<usize>, other: &Flat) {
        let (first, last) = (self.line_at(range.start), self.line_at(range.end));
        let added = other.blocks.len() - 1;
        self.blocks
            .splice(first + 1..=last, other.blocks[1..].iter().copied());
        let removed = last - first;
        let mut soft = Vec::with_capacity(self.soft.len() + other.soft.len());
        for &line in &self.soft {
            match usize::try_from(line) {
                Ok(at) if at <= first => soft.push(line),
                Ok(at) if at > last => soft.extend(u32::try_from(at - removed + added)),
                _ => {}
            }
        }
        soft.extend(
            other
                .soft
                .iter()
                .filter_map(|&line| u32::try_from(first).ok().map(|first| first + line)),
        );
        soft.sort_unstable();
        self.soft = soft;

        self.cut_marks(range.clone());
        let (gone, new) = (range.len(), other.text.len());
        for mark in &mut self.marks {
            if mark.start >= range.end {
                mark.start = mark.start - gone + new;
            }
            if mark.end >= range.end && mark.end > range.start {
                mark.end = mark.end - gone + new;
            }
        }
        self.marks.extend(other.marks.iter().map(|mark| {
            MarkRange::new(
                mark.start + range.start..mark.end + range.start,
                mark.mark.clone(),
            )
        }));
        self.text.replace_range(range, &other.text);
        self.sort_marks();
    }

    /// Takes every mark off `range`, splitting the ones that reach past both ends.
    fn cut_marks(&mut self, range: Range<usize>) {
        self.unmark(range, |_| true);
    }

    pub fn unmark(&mut self, range: Range<usize>, which: impl Fn(&Mark) -> bool) {
        let mut out = Vec::with_capacity(self.marks.len() + 1);
        for mark in self.marks.drain(..) {
            // An empty range still separates what is on both sides of it.
            let touches = mark.start < range.end.max(range.start + usize::from(range.is_empty()))
                && mark.end > range.start
                && (!range.is_empty() || mark.start < range.start);
            if !touches || !which(&mark.mark) {
                out.push(mark);
                continue;
            }
            // An object goes as a whole.
            if matches!(mark.mark, Mark::Pill(_)) {
                if range.is_empty() || mark.end <= range.start || mark.start >= range.end {
                    out.push(mark);
                }
                continue;
            }
            if mark.start < range.start {
                out.push(MarkRange::new(mark.start..range.start, mark.mark.clone()));
            }
            if mark.end > range.end {
                out.push(MarkRange::new(range.end..mark.end, mark.mark));
            }
        }
        self.marks = out;
    }

    pub fn mark(&mut self, range: Range<usize>, mark: Mark) {
        if !range.is_empty() {
            self.unmark(range.clone(), |other| other.same_kind(&mark));
            self.marks.push(MarkRange::new(range, mark));
            self.sort_marks();
        }
    }

    fn sort_marks(&mut self) {
        self.marks.retain(|mark| mark.start < mark.end);
        self.marks.sort_by_key(|mark| (mark.start, mark.end));
    }

    pub fn is_code(&self, line: usize) -> bool {
        self.blocks[line] == Block::Code
    }

    /// Whether inline code covers any of `range`.
    pub fn has_inline_code(&self, range: &Range<usize>) -> bool {
        self.marks
            .iter()
            .any(|mark| mark.mark == Mark::Code && mark.start < range.end && mark.end > range.start)
    }

    pub fn has_link(&self, range: &Range<usize>) -> bool {
        self.marks.iter().any(|mark| {
            matches!(mark.mark, Mark::Link(_)) && mark.start < range.end && mark.end > range.start
        })
    }

    /// Holds the lines to what a document can have, without touching the text: a nested item needs
    /// an item to be nested in, inline code has no other mark, and only paragraphs have breaks.
    pub fn repair(&mut self) {
        let mut deepest = 0;
        for line in 0..self.blocks.len() {
            if self.is_soft(line) && line > 0 {
                self.blocks[line] = self.blocks[line - 1];
                continue;
            }
            let block = self.blocks[line];
            match block.list_level() {
                Some(level) => {
                    let level = level.min(deepest);
                    self.blocks[line] = block.with_level(level);
                    deepest = level + 1;
                }
                None => deepest = 0,
            }
        }
        let blocks = &self.blocks;
        self.soft.retain(|&line| {
            usize::try_from(line).is_ok_and(|line| {
                !matches!(blocks.get(line), None | Some(Block::Code | Block::Rule))
            })
        });
        let code: Vec<Range<usize>> = self
            .marks
            .iter()
            .filter(|mark| mark.mark == Mark::Code)
            .map(MarkRange::range)
            .collect();
        for range in code {
            self.unmark(range, |mark| !matches!(mark, Mark::Code | Mark::Pill(_)));
        }
        self.sort_marks();
    }

    /// Whether the last line is one that can't be left: Tiptap keeps a paragraph after it.
    pub fn needs_paragraph_at_end(&self) -> bool {
        self.blocks
            .last()
            .is_some_and(|block| *block != Block::Paragraph)
    }

    pub fn add_paragraph_at_end(&mut self) {
        self.text.push('\n');
        self.blocks.push(Block::Paragraph);
    }
}
