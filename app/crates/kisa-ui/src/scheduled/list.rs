//! The rows, worked out from the feed: in what order, how high each is and where it stands. The view
//! only reads it, so that a frame costs the same however long the list is.

use super::notice::Notice;
use crate::rows::{Placed, Rows};
use kisa_contracts::{DeliveryState, ScheduledKey, ScheduledSummary};
use std::rc::Rc;

/// The recipient and the subject in their padding, and the line under the row.
const ROW: f32 = 67.0;
/// The start of the message, with the gap above it.
const PREVIEW: f32 = 22.0;
/// The line of attachments, likewise.
const ATTACHMENTS: f32 = 30.0;
/// What is wrong or under way, likewise.
const NOTICE: f32 = 22.0;

pub(super) struct Row {
    pub item: Rc<ScheduledSummary>,
    pub top: f32,
    pub height: f32,
}

impl Placed for Row {
    type Key = ScheduledKey;

    fn key(&self) -> &ScheduledKey {
        &self.item.key
    }

    fn top(&self) -> f32 {
        self.top
    }

    fn height(&self) -> f32 {
        self.height
    }
}

pub(super) type List = Rows<Row>;

/// The rows for these emails. What waits for the user comes first, then what is sent next.
pub(super) fn of(items: &[Rc<ScheduledSummary>]) -> List {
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
    let rows = items.into_iter().map(|item| {
        let height = height(&item);
        let row = Row { item, top, height };
        top += height;
        row
    });
    Rows::new(rows.collect())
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
