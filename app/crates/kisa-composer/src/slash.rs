//! The `/` that opens the template menu.

use std::ops::Range;

use rune::Block;

use crate::doc::ComposerDoc;
use crate::flat::Flat;
use crate::typing::{paragraph_at, readable};

/// A `/name` being typed at the caret.
#[derive(Clone, PartialEq, Eq)]
pub struct SlashQuery {
    /// The slash and the name, in the text of the edit.
    pub range: Range<usize>,
    pub query: String,
}

impl ComposerDoc {
    /// What the template menu looks for. The slash has to start a word in a plain paragraph.
    pub fn slash_query(&self) -> Option<SlashQuery> {
        let (from, caret) = self.edit.range();
        if from != caret || self.edit.is_composing() {
            return None;
        }
        let flat = Flat::of(&self.edit);
        let paragraph =
            paragraph_at(&flat, caret).filter(|paragraph| paragraph.block == Block::Paragraph)?;
        let start = paragraph.range.start;
        let before = readable(&flat, start..caret);
        let slash = before.rfind('/')?;
        let query = &before[slash + 1..];
        let ends = |c: char| c.is_whitespace() || c.is_control();
        if query.contains(ends) || !before[..slash].chars().next_back().is_none_or(ends) {
            return None;
        }
        Some(SlashQuery {
            range: start + slash..caret,
            query: query.to_owned(),
        })
    }

    /// Takes the typed `/name` back out once a template was chosen.
    pub fn remove_slash_query(&mut self, query: &SlashQuery) {
        self.edit.undo_group(|edit| {
            edit.set_selection(query.range.start, query.range.end);
            edit.insert("");
        });
        self.edited(None);
    }
}
