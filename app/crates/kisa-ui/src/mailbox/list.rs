//! The rows on screen, worked out from the engine's: which there are, in what order, how high each is
//! and where it stands. The mailbox and search results are both drawn from here.
//!
//! [`refresh`](super::refresh) works it out anew after every change, and the views only read it, so
//! that a frame costs the same however long the list is.

use crate::data::pending::Pending;
use crate::rows::{Placed, Rows};
use crate::ui::Ui;
use jiff::civil::Date;
use kisa_contracts::{ThreadKey, ThreadSummary};
use kisa_shared::dates::Dates;
use std::rc::Rc;

/// Three lines in their padding, and the line under the row.
const ROW: f32 = 89.0;
/// The line of attachments with the gap above it.
const ATTACHMENTS: f32 = 30.0;
/// What a day's heading adds to the row it stands in. It is a point higher, and that point covers the
/// line under the row before.
pub(super) const HEADING: f32 = 31.0;

pub(crate) struct Row {
    pub thread: Rc<ThreadSummary>,
    pub key: ThreadKey,
    pub top: f32,
    pub height: f32,
    pub day: Date,
    /// The day's heading stands over it.
    pub opens_day: bool,
}

impl Placed for Row {
    type Key = ThreadKey;

    fn key(&self) -> &ThreadKey {
        &self.key
    }

    fn top(&self) -> f32 {
        self.top
    }

    fn height(&self) -> f32 {
        self.height
    }
}

pub(crate) type List = Rows<Row>;

/// The rows for these conversations. Newest first, their days have headings.
pub(super) fn of(threads: Vec<Rc<ThreadSummary>>, dates: &Dates) -> List {
    let is_grouped = threads
        .windows(2)
        .all(|pair| pair[0].latest_at >= pair[1].latest_at);
    let mut days = Days::new(dates);
    let mut top = 0.0;
    let mut before = None;
    let rows = threads.into_iter().map(|thread| {
        let day = days.of(thread.latest_at);
        let opens_day = is_grouped && before != Some(day);
        before = Some(day);
        let mut height = ROW;
        if !thread.attachments.is_empty() {
            height += ATTACHMENTS;
        }
        if opens_day {
            height += HEADING;
        }
        let row = Row {
            key: thread.key(),
            thread,
            top,
            height,
            day,
            opens_day,
        };
        top += height;
        row
    });
    Rows::new(rows.collect())
}

/// Whether two lists look the same. Where a row stands follows from those above it.
pub(super) fn is_same(one: &List, other: &List) -> bool {
    let (one, other) = (one.rows(), other.rows());
    one.len() == other.len()
        && one.iter().zip(other).all(|(one, other)| {
            one.opens_day == other.opens_day
                && (Rc::ptr_eq(&one.thread, &other.thread) || one.thread == other.thread)
        })
}

/// Whether the days have headings. The first row then opens one.
pub(super) fn is_grouped(list: &List) -> bool {
    list.rows().first().is_some_and(|row| row.opens_day)
}

/// The day pinned to the top of the list, by its first row in view, and how far the next day has
/// pushed its heading up.
pub(super) fn pinned(list: &List, offset: f32) -> Option<(usize, f32)> {
    if !is_grouped(list) {
        return None;
    }
    let top = offset.max(0.0);
    let at = list.first_below(top);
    let row = list.rows().get(at)?;
    // Only a row whose end is near can have the next day right below it.
    let next = list.rows()[at + 1..]
        .iter()
        .take_while(|row| row.top - top < HEADING)
        .find(|next| next.day != row.day);
    Some((
        at,
        next.map_or(0.0, |next| next.top - top - HEADING).min(0.0),
    ))
}

/// The day of one row after the other. Rows mostly come newest first, so most are on the day of the
/// row before, and only another day needs the calendar.
struct Days<'a> {
    dates: &'a Dates,
    last: Option<(Date, i64, i64)>,
}

impl<'a> Days<'a> {
    fn new(dates: &'a Dates) -> Self {
        Self { dates, last: None }
    }

    fn of(&mut self, at: i64) -> Date {
        if let Some((day, start, end)) = self.last
            && (start..end).contains(&at)
        {
            return day;
        }
        let day = self.dates.day(at);
        let starts = |day: Date| {
            day.to_zoned_datetime(self.dates.time_zone().clone())
                .map(|start| start.timestamp().as_millisecond())
                .ok()
        };
        let next = day.tomorrow().ok().and_then(starts);
        self.last = starts(day).zip(next).map(|(start, end)| (day, start, end));
        day
    }
}

/// The mailbox's rows as they show, with what is under way laid over them.
pub(super) fn of_mailbox(ui: &Ui) -> Vec<Rc<ThreadSummary>> {
    let feed = &ui.main().mailbox.feed;
    let Some(scope) = feed.scope() else {
        return Vec::new();
    };
    shown(&ui.data.pending, feed.threads())
        .filter(|thread| scope.holds(thread))
        .collect()
}

/// Rows with what is under way laid over them, without those being deleted.
pub(crate) fn shown<'a>(
    pending: &'a Pending,
    threads: &'a [Rc<ThreadSummary>],
) -> impl Iterator<Item = Rc<ThreadSummary>> + 'a {
    threads.iter().filter_map(|thread| {
        if pending.is_changing(&thread.key()) {
            pending.row(thread).map(Rc::new)
        } else {
            Some(Rc::clone(thread))
        }
    })
}
