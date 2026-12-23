//! The rows on screen, worked out from the engine's: which there are, in what order, how high each is
//! and where it stands. The mailbox and search results are both drawn from here.
//!
//! [`refresh`](super::refresh) works it out anew after every change, and the views only read it, so
//! that a frame costs the same however long the list is.

use crate::data::pending::Pending;
use crate::ui::Ui;
use jiff::civil::Date;
use kisa_contracts::{ThreadKey, ThreadSummary};
use kisa_shared::dates::Dates;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

/// Three lines in their padding, and the line under the row.
const ROW: f32 = 89.0;
/// The line of attachments with the gap above it.
const ATTACHMENTS: f32 = 30.0;
/// What a day's heading adds to the row it stands in. It is a point higher, and that point covers the
/// line under the row before.
pub(super) const HEADING: f32 = 31.0;
/// Rows drawn beyond either edge.
const OVERSCAN: usize = 8;

pub(crate) struct Row {
    pub thread: Rc<ThreadSummary>,
    pub key: ThreadKey,
    pub top: f32,
    pub height: f32,
    pub day: Date,
    /// The day's heading stands over it.
    pub opens_day: bool,
}

impl Row {
    pub fn end(&self) -> f32 {
        self.top + self.height
    }
}

#[derive(Default)]
pub(crate) struct List {
    rows: Vec<Row>,
    at: HashMap<ThreadKey, usize>,
    /// Newest first, so the days have headings.
    is_grouped: bool,
}

impl List {
    pub fn new(threads: Vec<Rc<ThreadSummary>>, dates: &Dates) -> Self {
        let is_grouped = threads
            .windows(2)
            .all(|pair| pair[0].latest_at >= pair[1].latest_at);
        let mut days = Days::new(dates);
        let mut top = 0.0;
        let mut before = None;
        let rows: Vec<Row> = threads
            .into_iter()
            .map(|thread| {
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
            })
            .collect();
        let at = rows
            .iter()
            .enumerate()
            .map(|(index, row)| (row.key.clone(), index))
            .collect();
        Self {
            rows,
            at,
            is_grouped,
        }
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn is_grouped(&self) -> bool {
        self.is_grouped
    }

    pub fn height(&self) -> f32 {
        self.rows.last().map_or(0.0, Row::end)
    }

    pub fn position(&self, key: &ThreadKey) -> Option<usize> {
        self.at.get(key).copied()
    }

    pub fn get(&self, key: &ThreadKey) -> Option<&Row> {
        self.position(key).map(|at| &self.rows[at])
    }

    /// The first row that ends below `y`, or the number of rows.
    pub fn first_below(&self, y: f32) -> usize {
        self.rows.partition_point(|row| row.end() <= y)
    }

    /// The rows to draw for what is in view.
    pub fn drawn(&self, top: f32, viewport: f32) -> Range<usize> {
        let first = self.first_below(top);
        let end = self.rows.partition_point(|row| row.top < top + viewport);
        first.saturating_sub(OVERSCAN)..(end.max(first) + OVERSCAN).min(self.rows.len())
    }

    /// The day pinned to the top of the list, by a row of it, and how far the next day has pushed its
    /// heading up.
    pub fn pinned(&self, top: f32) -> Option<(usize, f32)> {
        if !self.is_grouped {
            return None;
        }
        let at = self.first_below(top);
        let row = self.rows.get(at)?;
        // Only a row whose end is near can have the next day right below it.
        let next = self.rows[at + 1..]
            .iter()
            .take_while(|row| row.top - top < HEADING)
            .find(|next| next.day != row.day);
        Some((
            at,
            next.map_or(0.0, |next| next.top - top - HEADING).min(0.0),
        ))
    }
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
