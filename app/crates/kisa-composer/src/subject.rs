//! The subject of a template: one line of text with variables in it.

use rune::{InputCause, Key, KeyEvent, Mark, MarkRange, TextEdit};

use crate::flat::Flat;
use crate::flatten::variable_pill;
use crate::typing::{make_variable, variables_in};

/// How long a subject can be, in UTF-16 units: a header line holds 998 characters.
pub const MAX_SUBJECT_LENGTH: usize = 998;

/// The subject editor's document. It holds what was typed, so it has no `Debug`.
pub struct SubjectDoc {
    edit: TextEdit,
    /// The last state that wasn't too long.
    kept: Flat,
}

impl SubjectDoc {
    pub fn new(subject: &str) -> Self {
        let mut flat = Flat {
            text: one_line(subject),
            ..Flat::default()
        };
        flat.blocks = vec![rune::Block::Paragraph];
        make_variables(&mut flat);
        let edit = TextEdit::from_parts(flat.text.clone(), flat.marks.clone(), flat.blocks.clone())
            .rich()
            .allow_marks([])
            .allow_blocks([]);
        Self { edit, kept: flat }
    }

    pub fn edit(&self) -> &TextEdit {
        &self.edit
    }

    pub fn edit_mut(&mut self) -> &mut TextEdit {
        &mut self.edit
    }

    /// The subject as it is stored, with its variables written out.
    pub fn text(&self) -> &str {
        &self.edit.text
    }

    /// Whether a key would do something a subject has no place for. Return is the form's.
    pub fn blocks_key(event: &KeyEvent) -> bool {
        matches!(event.key, Key::Tab) && !event.mods.cmd && !event.mods.ctrl
    }

    /// Has to run after Rune changed the edit by itself. A change that makes the subject too long
    /// is taken back.
    pub fn edited(&mut self, cause: Option<InputCause>) {
        if self.edit.is_composing() {
            return;
        }
        if length(&self.edit.text) > MAX_SUBJECT_LENGTH {
            let caret = self.edit.focus.min(self.kept.text.len());
            self.edit.amend_text(self.kept.text.clone());
            self.edit.set_marks(self.kept.marks.clone());
            let caret = (0..=caret)
                .rev()
                .find(|&at| self.edit.text.is_char_boundary(at))
                .unwrap_or(0);
            self.edit.set_caret(caret);
            return;
        }
        if matches!(cause, Some(InputCause::Typed | InputCause::ImeCommit))
            && self.edit.text[..self.edit.focus].ends_with("}}")
        {
            let mut flat = Flat::of(&self.edit);
            make_variables(&mut flat);
            self.edit.undo_group(|edit| edit.set_marks(flat.marks));
        }
        self.kept = Flat::of(&self.edit);
    }

    /// Pastes as much as fits, on one line.
    pub fn paste(&mut self, text: &str) {
        let (from, to) = self.edit.range();
        let free = MAX_SUBJECT_LENGTH
            .saturating_sub(length(&self.edit.text) - length(&self.edit.text[from..to]));
        let mut used = 0;
        let fitting: String = one_line(text)
            .chars()
            .take_while(|c| {
                used += c.len_utf16();
                used <= free
            })
            .collect();
        let end = from + fitting.len();
        self.edit.undo_group(|edit| {
            edit.insert(&fitting);
            let mut flat = Flat::of(edit);
            for found in variables_in(&fitting) {
                make_variable(&mut flat, from + found.start..from + found.end);
            }
            edit.set_marks(flat.marks);
            edit.set_caret(end);
        });
        self.kept = Flat::of(&self.edit);
    }

    pub fn insert_variable(&mut self, expression: &str) {
        let label = crate::tree::variable_label(expression);
        let (from, to) = self.edit.range();
        if length(&self.edit.text) - length(&self.edit.text[from..to]) + length(&label)
            <= MAX_SUBJECT_LENGTH
        {
            self.edit.insert_pill(variable_pill(expression), &label);
            self.kept = Flat::of(&self.edit);
        }
    }
}

fn make_variables(flat: &mut Flat) {
    let is_chip = |range: &MarkRange| matches!(range.mark, Mark::Pill(_));
    for found in variables_in(&flat.text) {
        if !flat
            .marks
            .iter()
            .any(|mark| is_chip(mark) && mark.start < found.end && mark.end > found.start)
        {
            make_variable(flat, found);
        }
    }
}

fn one_line(text: &str) -> String {
    text.replace("\r\n", " ").replace(['\r', '\n'], " ")
}

fn length(text: &str) -> usize {
    text.encode_utf16().count()
}
