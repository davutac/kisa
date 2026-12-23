//! The rows, worked out from the feed: in what order, how high each is and where it stands. The view
//! only reads it, so that a frame costs the same however long the list is.

use super::notice::Notice;
use super::scroll::Scroll;
use kisa_contracts::{DeliveryState, ScheduledKey, ScheduledSummary};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

/// The recipient and the subject in their padding, and the line under the row.
const ROW: f32 = 67.0;
/// The start of the message, with the gap above it.
const PREVIEW: f32 = 22.0;
/// The line of attachments, likewise.
const ATTACHMENTS: f32 = 30.0;
/// What is wrong or under way, likewise.
const NOTICE: f32 = 22.0;
/// Rows drawn beyond either edge.
const OVERSCAN: usize = 8;

pub(super) struct Row {
    pub item: Rc<ScheduledSummary>,
    pub top: f32,
    pub height: f32,
}

impl Row {
    pub fn end(&self) -> f32 {
        self.top + self.height
    }
}

#[derive(Default)]
pub(super) struct List {
    rows: Vec<Row>,
    at: HashMap<ScheduledKey, usize>,
}

impl List {
    /// What waits for the user comes first, then what is sent next.
    pub fn new(items: &[Rc<ScheduledSummary>]) -> Self {
        let mut items = items.to_vec();
        items.sort_by(|a, b| {
            let rank = |item: &ScheduledSummary| {
                (
                    item.delivery_state != DeliveryState::Attention,
                    item.scheduled_at,
                )
            };
            rank(a)
                .cmp(&rank(b))
                .then_with(|| a.key.account_id.cmp(&b.key.account_id))
                .then_with(|| a.key.draft_id.cmp(&b.key.draft_id))
        });
        let mut top = 0.0;
        let rows: Vec<Row> = items
            .into_iter()
            .map(|item| {
                let height = height(&item);
                let row = Row { item, top, height };
                top += height;
                row
            })
            .collect();
        let keys = rows.iter().enumerate();
        let at = keys.map(|(at, row)| (row.item.key.clone(), at)).collect();
        Self { rows, at }
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn height(&self) -> f32 {
        self.rows.last().map_or(0.0, Row::end)
    }

    pub fn position(&self, key: &ScheduledKey) -> Option<usize> {
        self.at.get(key).copied()
    }

    pub fn get(&self, key: &ScheduledKey) -> Option<&Row> {
        self.position(key).map(|at| &self.rows[at])
    }

    /// The first row that ends below `y`, or the number of rows.
    pub fn first_below(&self, y: f32) -> usize {
        self.rows.partition_point(|row| row.end() <= y)
    }

    /// The rows to draw for what is in view.
    pub fn drawn(&self, scroll: &Scroll) -> Range<usize> {
        let first = self.first_below(scroll.offset);
        let bottom = scroll.offset + scroll.viewport;
        let end = self.rows.partition_point(|row| row.top < bottom);
        first.saturating_sub(OVERSCAN)..(end.max(first) + OVERSCAN).min(self.rows.len())
    }
}

fn height(item: &ScheduledSummary) -> f32 {
    let mut height = ROW;
    if !item.preview.is_empty() {
        height += PREVIEW;
    }
    if !item.attachments.is_empty() {
        height += ATTACHMENTS;
    }
    if Notice::of(item).is_some() {
        height += NOTICE;
    }
    height
}

/// Whether the end of what was read is about to come into view.
pub(super) fn draws_last_row(list: &List, scroll: &Scroll) -> bool {
    scroll.viewport > 0.0 && list.drawn(scroll).end >= list.rows.len()
}
