//! What the lists of mail share: the mailbox, with search results in it, and Scheduled. Each keeps
//! its own rows and what is done to them; where rows stand, how the list scrolls and which row comes
//! next are the same for both.
//!
//! - [`Rows`]: the rows in their order, with where each stands
//! - [`scroll`]: where the list is, and how the keyboard moves it
//! - [`parts`]: what is drawn the same in every row

pub(crate) mod parts;
pub(crate) mod scroll;

use crate::nav::Direction;
use rune::Tx;
use scroll::Scroll;
use std::collections::HashMap;
use std::hash::Hash;
use std::ops::Range;

/// Rows drawn beyond either edge.
const OVERSCAN: usize = 8;

/// A row that has its place in a list.
pub(crate) trait Placed {
    /// Names it, together with its account.
    type Key: Clone + Eq + Hash;

    fn key(&self) -> &Self::Key;
    fn top(&self) -> f32;
    fn height(&self) -> f32;

    fn end(&self) -> f32 {
        self.top() + self.height()
    }
}

/// Rows from the top down, each where the one before ends. Views only read them, so that a frame
/// costs the same however long the list is.
pub(crate) struct Rows<R: Placed> {
    rows: Vec<R>,
    at: HashMap<R::Key, usize>,
}

impl<R: Placed> Default for Rows<R> {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl<R: Placed> Rows<R> {
    pub fn new(rows: Vec<R>) -> Self {
        let keys = rows.iter().enumerate();
        let at = keys.map(|(at, row)| (row.key().clone(), at)).collect();
        Self { rows, at }
    }

    pub fn rows(&self) -> &[R] {
        &self.rows
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn height(&self) -> f32 {
        self.rows.last().map_or(0.0, R::end)
    }

    pub fn position(&self, key: &R::Key) -> Option<usize> {
        self.at.get(key).copied()
    }

    pub fn get(&self, key: &R::Key) -> Option<&R> {
        self.position(key).map(|at| &self.rows[at])
    }

    /// The first row that ends below `y`, or the number of rows.
    pub fn first_below(&self, y: f32) -> usize {
        self.rows.partition_point(|row| row.end() <= y)
    }

    /// The rows to draw for what is in view.
    pub fn drawn(&self, top: f32, viewport: f32) -> Range<usize> {
        let first = self.first_below(top);
        let end = self.rows.partition_point(|row| row.top() < top + viewport);
        first.saturating_sub(OVERSCAN)..(end.max(first) + OVERSCAN).min(self.rows.len())
    }

    /// The row after the current one, or before it. With none current, the first in view, or the last.
    pub fn step(
        &self,
        scroll: &Scroll,
        current: Option<&R::Key>,
        direction: Direction,
    ) -> Option<usize> {
        let last = self.rows.len().checked_sub(1)?;
        let current = current.and_then(|key| self.position(key));
        let is_in_view = |at: &usize| scroll.is_in_view(&self.rows[*at]);
        let mut drawn = self.drawn(scroll.offset, scroll.viewport);
        Some(match (current, direction) {
            (Some(at), Direction::Forward) => (at + 1).min(last),
            (Some(at), Direction::Back) => at.saturating_sub(1),
            (None, Direction::Forward) => drawn.find(is_in_view).unwrap_or(0),
            (None, Direction::Back) => drawn.rev().find(is_in_view).unwrap_or(last),
        })
    }

    /// The row that takes the place of one that has left since `before`: the next one still there, else
    /// the one before it.
    pub fn successor(&self, before: &Self, gone: &R::Key) -> Option<&R::Key> {
        let (above, below) = before.rows.split_at(before.position(gone)?);
        let mut nearest = below.iter().chain(above.iter().rev());
        nearest.find_map(|row| self.get(row.key())).map(R::key)
    }
}

/// The pointer came to a row or left it. It can come to the next one first.
pub(crate) fn hover<K: Clone + PartialEq>(
    hovered: &mut Option<K>,
    key: &K,
    is_inside: bool,
    tx: &mut Tx,
) {
    if is_inside {
        *hovered = Some(key.clone());
    } else if hovered.as_ref() == Some(key) {
        *hovered = None;
    } else {
        tx.live_only();
    }
}
