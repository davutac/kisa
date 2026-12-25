//! How far each account's mail is indexed, how long the rest may take, and who is syncing now.

use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{AccountId, EpochMs, IndexProgress, IndexStatus};
use rune::Tx;
use std::collections::HashMap;

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// Less of a run than this says more about what the indexer did in that moment than about its pace.
const MIN_ELAPSED: i64 = 15_000;
const MIN_THREADS: u64 = 20;
/// Whole minutes are shown anyway. This keeps the text still between two events.
const ETA_STEP: i64 = 30_000;

#[derive(Clone, Copy)]
struct Sample {
    at: EpochMs,
    threads: u64,
}

#[derive(Default)]
pub struct Index {
    progress: Vec<IndexProgress>,
    /// The first sample of each running account's present run.
    started: HashMap<AccountId, Sample>,
    remaining: HashMap<AccountId, i64>,
    syncing: Vec<AccountId>,
    has_progress_event: bool,
    has_sync_event: bool,
}

impl Index {
    pub fn all(&self) -> &[IndexProgress] {
        &self.progress
    }

    pub fn of(&self, account_id: &AccountId) -> Option<&IndexProgress> {
        self.progress
            .iter()
            .find(|progress| progress.account_id == *account_id)
    }

    pub fn is_running(&self, account_ids: &[AccountId]) -> bool {
        self.progress.iter().any(|progress| {
            progress.status == IndexStatus::Running && account_ids.contains(&progress.account_id)
        })
    }

    /// In milliseconds, measured from the pace seen in this session. `None` until there is enough to
    /// measure.
    pub fn remaining(&self, account_id: &AccountId) -> Option<i64> {
        self.remaining.get(account_id).copied()
    }

    /// Whether the account is being checked for new mail right now.
    pub fn is_syncing(&self, account_id: &AccountId) -> bool {
        self.syncing.contains(account_id)
    }

    pub fn syncing(&self) -> &[AccountId] {
        &self.syncing
    }

    fn set(&mut self, progress: Vec<IndexProgress>, now: EpochMs) {
        self.remaining.clear();
        for entry in &progress {
            // Time in which nothing ran must not count into the pace.
            if entry.status != IndexStatus::Running {
                self.started.remove(&entry.account_id);
                continue;
            }
            let sample = Sample {
                at: now,
                threads: entry.indexed_threads,
            };
            let first = self
                .started
                .entry(entry.account_id.clone())
                .or_insert(sample);
            // A count that went back belongs to another run.
            if sample.threads < first.threads {
                *first = sample;
            }
            let Some(estimated) = entry.estimated_threads else {
                continue;
            };
            let left = estimated.saturating_sub(entry.indexed_threads);
            if let Some(remaining) = estimate(*first, sample, left) {
                self.remaining.insert(entry.account_id.clone(), remaining);
            }
        }
        self.progress = progress;
    }
}

#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "thread counts and hours stay far below what a double holds exactly"
)]
fn estimate(first: Sample, latest: Sample, left: u64) -> Option<i64> {
    let elapsed = latest.at - first.at;
    let indexed = latest.threads - first.threads;
    if elapsed < MIN_ELAPSED || indexed < MIN_THREADS || left == 0 {
        return None;
    }
    let remaining = left as f64 / (indexed as f64 / elapsed as f64);
    Some((remaining / ETA_STEP as f64).round() as i64 * ETA_STEP)
}

/// Coarse on purpose: the estimate is not good to the minute.
pub fn format_remaining(remaining: i64) -> String {
    let minutes = |time: i64| (time + MINUTE / 2) / MINUTE;
    if remaining >= DAY {
        return "over a day left".to_owned();
    }
    if remaining < MINUTE {
        return "less than a minute left".to_owned();
    }
    if remaining < HOUR {
        return format!("~{} min left", minutes(remaining));
    }
    match (remaining / HOUR, minutes(remaining % HOUR)) {
        (hours, 0) => format!("~{hours} h left"),
        (hours, 60) => format!("~{} h left", hours + 1),
        (hours, minutes) => format!("~{hours} h {minutes} min left"),
    }
}

pub(super) fn load(ui: &Ui) {
    // An event that arrives before the answer is newer than it.
    ui.ask_bare(
        MAIN,
        |service, done| service.index_progress(done),
        |ui, progress, _| {
            if !ui.data.index.has_progress_event {
                ui.data.index.set(progress, ui.clock.now());
            }
        },
    );
    ui.ask_bare(
        MAIN,
        |service, done| service.sync_status(done),
        |ui, syncing, _| {
            if !ui.data.index.has_sync_event {
                ui.data.index.syncing = syncing;
            }
        },
    );
}

pub(crate) fn progress_changed(ui: &mut Ui, progress: Vec<IndexProgress>, tx: &mut Tx) {
    let now = ui.clock.now();
    let index = &mut ui.data.index;
    index.has_progress_event = true;
    let is_same = index.progress == progress;
    let status = |of: &IndexProgress| (of.account_id.clone(), of.status);
    let has_status_changed = !index
        .progress
        .iter()
        .map(status)
        .eq(progress.iter().map(status));
    if has_status_changed {
        tx.animated();
    }
    let remaining = index.remaining.clone();
    index.set(progress, now);
    if is_same && index.remaining == remaining {
        tx.live_only();
    }
    if has_status_changed {
        crate::shell::offer_styles(ui);
    }
}

pub(crate) fn sync_changed(ui: &mut Ui, syncing: Vec<AccountId>, tx: &mut Tx) {
    let index = &mut ui.data.index;
    index.has_sync_event = true;
    if index.syncing == syncing {
        tx.live_only();
    } else {
        // The accounts' icons fade into one another.
        tx.animated();
    }
    index.syncing = syncing;
}
