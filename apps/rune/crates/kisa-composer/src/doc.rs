//! The document a composer edits, and the only way it gets out again.

use std::fmt;
use std::ops::Range;

use rune::{Block, InputCause, Mark, TextEdit};

use crate::flat::Flat;
use crate::flatten::{build, flatten};
use crate::html::{parse, to_html};
use crate::paste;
use crate::plain_text::{selection_text, to_text};
use crate::tree::{Node, is_empty};
use crate::typing;

/// What a composer holds, ready to store or send.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct ComposerValue {
    pub html: String,
    pub text: String,
    /// Nothing was written. An image, a line break or a rule counts as writing.
    pub is_empty: bool,
}

impl fmt::Debug for ComposerValue {
    /// Sizes only: this ends up in logs, and the message must not.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ComposerValue")
            .field("html_bytes", &self.html.len())
            .field("text_bytes", &self.text.len())
            .field("is_empty", &self.is_empty)
            .finish()
    }
}

impl ComposerValue {
    pub(crate) fn of(nodes: &[Node]) -> Self {
        Self {
            html: to_html(nodes),
            text: to_text(nodes),
            is_empty: is_empty(nodes),
        }
    }

    /// The value of stored HTML, without an editor. The HTML itself is kept as it is.
    pub fn from_html(html: &str) -> Self {
        Self {
            html: html.to_owned(),
            ..Self::of(&parse(html))
        }
    }
}

/// A state of the edit whose HTML is known, because the edit was made from it.
struct Known {
    flat: Flat,
    value: ComposerValue,
}

/// A message being written: Rune's `TextEdit` with Kisa's HTML on both ends of it.
///
/// `TextEdit` holds less than HTML can say (see `flatten`). So whenever the document is what it was
/// made from, unedited or undone back to it, [`value`](Self::value) gives that HTML unchanged. From
/// the first edit on it is written from what the editor shows.
pub struct ComposerDoc {
    pub(crate) edit: TextEdit,
    known: Vec<Known>,
    pub(crate) has_variables: bool,
    /// Where an input rule just ran, for Backspace to take back.
    pub(crate) after_rule: Option<(u64, usize)>,
    /// Where the marks of the text typed next were set, as opposed to taken from the text around.
    typing_set: Option<(u64, usize)>,
}

impl fmt::Debug for ComposerDoc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ComposerDoc")
            .field("bytes", &self.edit.text.len())
            .finish_non_exhaustive()
    }
}

impl Default for ComposerDoc {
    fn default() -> Self {
        Self::new("")
    }
}

impl ComposerDoc {
    pub fn new(html: &str) -> Self {
        let nodes = parse(html);
        let flat = editable(&nodes);
        let caret = flat.text.len();
        let mut edit = TextEdit::from_parts(flat.text, flat.marks, flat.blocks)
            .rich()
            .with_soft_breaks(flat.soft)
            .with_return_inserts_newline(true)
            .allow_marks([
                Mark::Bold,
                Mark::Italic,
                Mark::Underline,
                Mark::Strike,
                Mark::Code,
                Mark::Link(String::new()),
            ])
            .allow_blocks([
                Block::Paragraph,
                Block::Bullet(0),
                Block::Numbered(0),
                Block::Quote,
                Block::Code,
                Block::Rule,
            ]);
        edit.set_caret(caret);
        let value = ComposerValue {
            html: html.to_owned(),
            ..ComposerValue::of(&nodes)
        };
        let known = vec![Known {
            flat: Flat::of(&edit),
            value,
        }];
        Self {
            edit,
            known,
            has_variables: false,
            after_rule: None,
            typing_set: None,
        }
    }

    /// Turns `{{…}}` into a variable as it is typed or pasted, as in a template.
    #[must_use]
    pub fn with_variables(mut self, on: bool) -> Self {
        self.has_variables = on;
        self
    }

    /// The edit, for the element that shows it. Call [`edited`](Self::edited) after changing it.
    pub fn edit(&self) -> &TextEdit {
        &self.edit
    }

    pub fn edit_mut(&mut self) -> &mut TextEdit {
        &mut self.edit
    }

    /// What to store or send.
    pub fn value(&self) -> ComposerValue {
        let flat = Flat::of(&self.edit);
        match self.known.iter().rev().find(|known| known.flat == flat) {
            Some(known) => known.value.clone(),
            None => ComposerValue::of(&sendable(flat)),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.value().is_empty
    }

    /// Whether the editor shows its placeholder: one empty paragraph and nothing else.
    pub fn shows_placeholder(&self) -> bool {
        self.edit.text.is_empty()
            && self
                .edit
                .blocks()
                .iter()
                .all(|block| *block == Block::Paragraph)
    }

    /// Replaces everything as one step that can be undone, and puts the caret at the end.
    pub fn replace_content(&mut self, html: &str) {
        let nodes = parse(html);
        let flat = editable(&nodes);
        let end = flat.text.len();
        self.put(flat, end..end, None);
        // What this gives is Tiptap's output for the HTML, not the HTML itself: it was applied to
        // the document, so it counts as an edit.
        let mut nodes = nodes;
        end_with_paragraph(&mut nodes);
        self.known.push(Known {
            flat: Flat::of(&self.edit),
            value: ComposerValue::of(&nodes),
        });
    }

    pub fn undo(&mut self) {
        self.edit.undo();
        self.edited(Some(InputCause::Undo));
    }

    pub fn redo(&mut self) {
        self.edit.redo();
        self.edited(Some(InputCause::Redo));
    }

    /// Has to run after Rune changed the edit by itself. Applies the input rules to what was typed
    /// and keeps the document one that can be edited and sent.
    pub fn edited(&mut self, cause: Option<InputCause>) {
        self.after_rule = None;
        if matches!(cause, Some(InputCause::Typed | InputCause::ImeCommit))
            && !self.edit.is_composing()
        {
            self.follow_typing();
        }
        let restored = matches!(cause, Some(InputCause::Undo | InputCause::Redo));
        self.tidy(!restored);
    }

    fn follow_typing(&mut self) {
        let (from, caret) = self.edit.range();
        if from != caret {
            return;
        }
        let flat = Flat::of(&self.edit);
        let marks = self.edit.active_marks();
        if let Some(done) = typing::rule(&flat, caret, &marks, self.has_variables) {
            self.put(done.flat, done.caret..done.caret, Some(done.marks));
            self.after_rule = Some(self.here());
        } else if let Some(flat) = typing::link_before_space(flat, caret) {
            let marks = marks
                .into_iter()
                .filter(|mark| !matches!(mark, Mark::Link(_)))
                .collect();
            self.put(flat, caret..caret, Some(marks));
        }
    }

    /// Repairs lines and marks in place. These aren't steps of their own: undoing goes back past
    /// them. `may_add_text` is off after undo and redo, whose history has to match the text.
    fn tidy(&mut self, may_add_text: bool) {
        if self.edit.is_composing() {
            return;
        }
        let before = Flat::of(&self.edit);
        let mut flat = before.clone();
        flat.repair();
        if flat.needs_paragraph_at_end() {
            if may_add_text {
                flat.add_paragraph_at_end();
                self.edit.amend_text(flat.text.clone());
            } else if flat.text.ends_with('\n') {
                // The history has the line that was added here, but not what kind it was.
                let last = flat.blocks.len() - 1;
                flat.set_soft(last..last + 1, false);
                flat.set_block(last..last + 1, Block::Paragraph);
            }
        }
        if flat != before {
            self.put_lines(&flat);
        }
    }

    /// Replaces the document as one undo step. `marks` are the marks the next typed text gets,
    /// when they aren't the ones around the caret.
    pub(crate) fn put(
        &mut self,
        mut flat: Flat,
        selection: Range<usize>,
        marks: Option<Vec<Mark>>,
    ) {
        flat.repair();
        if flat.needs_paragraph_at_end() {
            flat.add_paragraph_at_end();
        }
        self.edit.undo_group(|edit| {
            let (changed, new) = difference(&edit.text, &flat.text);
            if !changed.is_empty() || !new.is_empty() {
                // Rune replaces a chip as a whole when a change reaches into it, but the change was
                // worked out on the text. Without marks there are no chips.
                edit.set_marks(Vec::new());
                edit.set_selection(changed.start, changed.end);
                edit.insert(new);
            }
            set_lines(edit, &flat);
            edit.set_selection(selection.start, selection.end);
            edit.clear_typing_style();
        });
        self.typing_set = None;
        if let Some(marks) = marks {
            self.type_with(&marks);
        }
    }

    fn put_lines(&mut self, flat: &Flat) {
        set_lines(&mut self.edit, flat);
    }

    fn here(&self) -> (u64, usize) {
        (self.edit.content_revision(), self.edit.focus)
    }

    /// Whether [`type_with`](Self::type_with) ran and nothing was typed or moved since.
    pub(crate) fn has_typing_style(&self) -> bool {
        self.typing_set == Some(self.here())
    }

    /// Sets the marks the next typed text gets.
    pub(crate) fn type_with(&mut self, marks: &[Mark]) {
        for mark in self.edit.active_marks() {
            if !marks.contains(&mark) {
                self.edit.remove_mark(&mark);
            }
        }
        for mark in marks {
            if !self.edit.active_marks().contains(mark) {
                self.edit.set_mark(mark.clone());
            }
        }
        self.typing_set = Some(self.here());
    }

    /// The selection as the plain text and the HTML that copying puts on the clipboard.
    pub fn selected(&self) -> Option<ComposerValue> {
        let (from, to) = self.edit.range();
        if from == to {
            return None;
        }
        let mut flat = Flat::of(&self.edit);
        let (first, last) = (flat.line_at(from), flat.line_at(to));
        let mut from = from;
        // A cut line doesn't go on with a paragraph that isn't there.
        let mut line = first;
        while flat.is_soft(line) && line > 0 {
            line -= 1;
        }
        let block = flat.blocks[line];
        flat.text.truncate(to);
        flat.text.drain(..from);
        flat.marks.retain_mut(|mark| {
            mark.start = mark.start.max(from) - from;
            mark.end = mark.end.min(to).saturating_sub(from);
            mark.start < mark.end
        });
        from = first;
        flat.blocks = flat.blocks[first..=last].to_vec();
        flat.blocks[0] = block;
        flat.soft = flat
            .soft
            .iter()
            .filter_map(|&at| {
                usize::try_from(at)
                    .ok()
                    .filter(|at| *at > from && *at <= last)
            })
            .filter_map(|at| u32::try_from(at - from).ok())
            .collect();
        let nodes = build(&flat);
        let value = ComposerValue {
            text: selection_text(&nodes),
            ..ComposerValue::of(&nodes)
        };
        Some(ComposerValue {
            html: paste::as_copied(&value.html, &nodes),
            ..value
        })
    }

    /// Deletes the selection, as cutting does.
    pub fn delete_selection(&mut self) {
        if self.delete_everything() {
            return;
        }
        if self.edit.anchor != self.edit.focus {
            self.edit.undo_group(|edit| edit.insert(""));
            self.edited(Some(InputCause::Cut));
        }
    }

    /// Deleting all of a message also takes the list, quote or code block it started with.
    pub(crate) fn delete_everything(&mut self) -> bool {
        let (from, to) = self.edit.range();
        let is_all = from == 0 && to == self.edit.text.len() && from != to;
        if is_all {
            self.put(
                Flat {
                    blocks: vec![Block::Paragraph],
                    ..Flat::default()
                },
                0..0,
                None,
            );
        }
        is_all
    }

    /// The content ids of the inline images still in the message.
    pub fn content_ids(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for (_, id) in self.edit.pills() {
            if let Some(id) = id.strip_prefix("cid:")
                && !out.iter().any(|known| known == id)
            {
                out.push(id.to_owned());
            }
        }
        out
    }
}

/// The document as the edit holds it. The paragraph after a list, quote, code block or rule is
/// there from the start, for the caret to go to. It isn't part of the message until it is edited.
pub(crate) fn editable(nodes: &[Node]) -> Flat {
    let mut flat = flatten(nodes);
    if flat.needs_paragraph_at_end() {
        flat.add_paragraph_at_end();
    }
    flat
}

/// The tree for an edited document. `tidy` can't always run before this does, so it doesn't rely
/// on it.
fn sendable(mut flat: Flat) -> Vec<Node> {
    flat.repair();
    let mut nodes = build(&flat);
    end_with_paragraph(&mut nodes);
    nodes
}

pub(crate) fn end_with_paragraph(nodes: &mut Vec<Node>) {
    if !matches!(nodes.last(), Some(Node::Paragraph(_))) {
        nodes.push(Node::Paragraph(Vec::new()));
    }
}

fn set_lines(edit: &mut TextEdit, flat: &Flat) {
    edit.set_blocks(flat.blocks.clone());
    edit.set_soft_breaks(flat.soft.clone());
    edit.set_marks(flat.marks.clone());
}

/// The part of `before` that changed, and what `after` has in its place.
fn difference<'a>(before: &str, after: &'a str) -> (Range<usize>, &'a str) {
    let common = |a: &mut dyn Iterator<Item = char>, b: &mut dyn Iterator<Item = char>| -> usize {
        a.zip(b)
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len_utf8())
            .sum()
    };
    let start = common(&mut before.chars(), &mut after.chars());
    let end = common(
        &mut before[start..].chars().rev(),
        &mut after[start..].chars().rev(),
    );
    (start..before.len() - end, &after[start..after.len() - end])
}
