//! The keys Rune's editor doesn't have or does differently from Tiptap.

use std::ops::Range;
use std::sync::LazyLock;

use rune::{Block, Chord, Key, KeyEvent, Mark, Mods};

use crate::commands::Command;
use crate::doc::ComposerDoc;
use crate::flat::Flat;
use crate::lists;
use crate::typing::{is_fence, link_word};

/// The shortcuts of the editor itself. They can't be changed in the settings.
static CHORDS: LazyLock<Vec<(Chord, Command)>> = LazyLock::new(|| {
    [
        ("mod+b", Command::Bold),
        ("mod+i", Command::Italic),
        ("mod+u", Command::Underline),
        ("mod+e", Command::Code),
        ("mod+shift+s", Command::Strike),
        ("mod+shift+7", Command::NumberedList),
        ("mod+shift+8", Command::BulletList),
        ("mod+shift+b", Command::Quote),
        ("mod+alt+c", Command::CodeBlock),
        ("mod+alt+0", Command::Paragraph),
        ("mod+z", Command::Undo),
        ("mod+shift+z", Command::Redo),
        ("mod+y", Command::Redo),
    ]
    .into_iter()
    .filter_map(|(chord, command)| Some((Chord::parse(chord).ok()?, command)))
    .collect()
});

/// The command a key runs in the editor.
pub fn command_for(event: &KeyEvent) -> Option<Command> {
    CHORDS
        .iter()
        .find(|(chord, _)| chord.matches(event))
        .map(|(_, command)| *command)
}

/// Whether a key asks to paste without the formatting. The clipboard is the view's to read.
pub(crate) fn is_plain_paste(event: &KeyEvent) -> bool {
    static CHORD: LazyLock<Option<Chord>> = LazyLock::new(|| Chord::parse("mod+alt+shift+v").ok());
    CHORD.as_ref().is_some_and(|chord| chord.matches(event))
}

fn empty() -> Flat {
    Flat {
        blocks: vec![Block::Paragraph],
        ..Flat::default()
    }
}

impl ComposerDoc {
    /// Handles a key before Rune's editor does. `false` leaves it to the editor, whose change then
    /// has to go to [`edited`](Self::edited).
    pub fn key(&mut self, event: &KeyEvent) -> bool {
        // An input method owns every key while it is composing.
        if self.edit.is_composing() {
            return false;
        }
        if let Some(command) = command_for(event) {
            self.run(command);
            return true;
        }
        let Mods {
            shift,
            cmd,
            alt,
            ctrl,
            logo,
        } = event.mods;
        let bare = !cmd && !alt && !ctrl && !logo;
        match event.key {
            Key::Enter if bare && shift => {
                self.break_line();
                true
            }
            Key::Enter if bare => {
                self.enter();
                true
            }
            Key::Tab if bare => self.tab(shift),
            Key::Backspace | Key::Delete if bare && self.delete_everything() => true,
            Key::Backspace if bare => self.backspace(),
            Key::Text(_) if !cmd && !ctrl && !logo => {
                let marks = self.marks_here();
                if marks != self.edit.active_marks() {
                    self.type_with(&marks);
                }
                false
            }
            _ => false,
        }
    }

    /// Replaces the selection and gives the document with the caret in it.
    fn without_selection(&self) -> (Flat, usize) {
        let (from, to) = self.edit.range();
        let mut flat = Flat::of(&self.edit);
        if from != to {
            flat.splice(from..to, &empty());
        }
        (flat, from)
    }

    /// The marks that go on after a line ends. A link ends with it.
    fn marks_after_break(&self) -> Vec<Mark> {
        self.marks_here()
            .into_iter()
            .filter(|mark| !matches!(mark, Mark::Link(_)))
            .collect()
    }

    fn enter(&mut self) {
        let marks = self.marks_after_break();
        let (mut flat, caret) = self.without_selection();
        let line = flat.line_at(caret);
        let block = flat.blocks[line];
        if block == Block::Code {
            self.enter_in_code(flat, caret, line);
            return;
        }
        let Some(paragraph) = flat
            .paragraphs()
            .into_iter()
            .find(|paragraph| paragraph.lines.contains(&line))
        else {
            return;
        };
        if paragraph.range.is_empty() && block != Block::Paragraph {
            if !lists::outdent(&mut flat, caret, caret) {
                flat.set_block(paragraph.lines, Block::Paragraph);
            }
            self.put(flat, caret..caret, Some(marks));
            return;
        }
        if block == Block::Paragraph && is_fence(&flat.text[paragraph.range.start..caret]) {
            flat.splice(paragraph.range.start..caret, &empty());
            flat.set_soft(paragraph.lines.clone(), false);
            flat.set_block(paragraph.lines, Block::Code);
            self.put(flat, paragraph.range.start..paragraph.range.start, None);
            return;
        }
        link_word(&mut flat, caret);
        flat.splice(
            caret..caret,
            &Flat {
                text: "\n".into(),
                blocks: vec![block; 2],
                ..Flat::default()
            },
        );
        self.put(flat, caret + 1..caret + 1, Some(marks));
    }

    /// A line break, or the way out after two empty lines at the end of the block.
    fn enter_in_code(&mut self, mut flat: Flat, caret: usize, line: usize) {
        let ends_block =
            flat.lines()[line].end == caret && flat.blocks.get(line + 1) != Some(&Block::Code);
        let is_third = line >= 2 && flat.is_code(line - 2) && flat.text[..caret].ends_with("\n\n");
        if ends_block && is_third {
            // The second empty line becomes the paragraph after the block.
            flat.splice(caret - 1..caret, &empty());
            flat.set_block(line - 1..line, Block::Paragraph);
            self.put(flat, caret - 1..caret - 1, None);
            return;
        }
        flat.splice(
            caret..caret,
            &Flat {
                text: "\n".into(),
                blocks: vec![Block::Code; 2],
                ..Flat::default()
            },
        );
        self.put(flat, caret + 1..caret + 1, None);
    }

    /// Goes on with the paragraph on a new line. In a code block it leaves the block.
    fn break_line(&mut self) {
        let marks = self.marks_after_break();
        let (mut flat, caret) = self.without_selection();
        let line = flat.line_at(caret);
        let block = flat.blocks[line];
        if block == Block::Code {
            let last = (line..flat.blocks.len())
                .take_while(|&line| flat.is_code(line))
                .last()
                .unwrap_or(line);
            let end = flat.lines()[last].end;
            flat.splice(
                end..end,
                &Flat {
                    text: "\n".into(),
                    blocks: vec![Block::Code, Block::Paragraph],
                    ..Flat::default()
                },
            );
            self.put(flat, end + 1..end + 1, None);
            return;
        }
        link_word(&mut flat, caret);
        // The break itself carries no mark: splicing cuts a mark that goes across it.
        flat.splice(
            caret..caret,
            &Flat {
                text: "\n".into(),
                blocks: vec![block; 2],
                soft: vec![1],
                ..Flat::default()
            },
        );
        self.put(flat, caret + 1..caret + 1, Some(marks));
    }

    /// Moves list items. Anywhere else the key isn't the editor's.
    fn tab(&mut self, out: bool) -> bool {
        if !self.edit.selection_in_list() {
            return false;
        }
        self.after_rule = None;
        let marks = self.marks_here();
        let (from, to) = self.edit.range();
        let mut flat = Flat::of(&self.edit);
        let moved = if out {
            lists::outdent(&mut flat, from, to)
        } else {
            lists::indent(&mut flat, from, to)
        };
        if moved {
            let (anchor, focus) = (self.edit.anchor, self.edit.focus);
            self.put(flat, anchor..focus, (from == to).then_some(marks));
        }
        true
    }

    fn backspace(&mut self) -> bool {
        let (from, to) = self.edit.range();
        if self.after_rule.take() == Some((self.edit.content_revision(), from)) && from == to {
            self.undo();
            return true;
        }
        if from != to {
            return false;
        }
        let flat = Flat::of(&self.edit);
        let line = flat.line_at(from);
        if flat.lines()[line].start != from || flat.is_soft(line) {
            return false;
        }
        let above = line.checked_sub(1).map(|line| flat.blocks[line]);
        let is_kept_paragraph = line + 1 == flat.blocks.len()
            && flat.lines()[line].is_empty()
            && flat.blocks[line] == Block::Paragraph
            && above.is_some_and(|above| above != Block::Paragraph);
        match flat.blocks[line] {
            Block::Bullet(_) | Block::Numbered(_) => self.take_out(flat, from, |flat| {
                lists::outdent(flat, from, from);
            }),
            Block::Quote => self.take_out(flat, from, |flat| {
                let lines = paragraph_lines(flat, line);
                flat.set_block(lines, Block::Paragraph);
            }),
            // Removing it would only bring it back, so the caret goes where it would have ended up.
            _ if is_kept_paragraph => {
                if above != Some(Block::Rule) {
                    self.edit.set_caret(from - 1);
                }
                true
            }
            Block::Paragraph if above == Some(Block::Rule) => {
                self.take_out(flat, from - 1, |flat| {
                    flat.splice(from - 1..from, &empty());
                    flat.set_block(line - 1..line, Block::Paragraph);
                })
            }
            _ => false,
        }
    }

    fn take_out(&mut self, mut flat: Flat, caret: usize, change: impl FnOnce(&mut Flat)) -> bool {
        let marks = self.marks_here();
        change(&mut flat);
        self.put(flat, caret..caret, Some(marks));
        true
    }
}

fn paragraph_lines(flat: &Flat, line: usize) -> Range<usize> {
    let end = (line + 1..flat.blocks.len())
        .take_while(|&line| flat.is_soft(line))
        .last()
        .unwrap_or(line);
    line..end + 1
}
