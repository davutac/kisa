use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use rusqlite::Connection;

/// Foreground jobs that may run in a row while a background one waits.
const FOREGROUND_RUN: u32 = 8;

/// Who is waiting: the user, or background work such as indexing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lane {
    Foreground,
    Background,
}

pub(crate) type Job = Box<dyn FnOnce(&mut Connection) + Send>;

#[derive(Default)]
struct State {
    foreground: VecDeque<Job>,
    background: VecDeque<Job>,
    /// Foreground jobs taken since the last background one.
    foreground_run: u32,
    closed: bool,
}

/// The jobs waiting for one database thread. What was accepted before the queue
/// closed still runs; nothing is accepted afterwards.
#[derive(Default)]
pub(crate) struct Queue {
    state: Mutex<State>,
    changed: Condvar,
}

impl Queue {
    fn lock(&self) -> MutexGuard<'_, State> {
        // No code that can panic runs under this lock.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the job was accepted.
    pub(crate) fn push(&self, lane: Lane, job: Job) -> bool {
        let mut state = self.lock();

        if state.closed {
            return false;
        }

        match lane {
            Lane::Foreground => state.foreground.push_back(job),
            Lane::Background => state.background.push_back(job),
        }
        self.changed.notify_one();

        true
    }

    pub(crate) fn close(&self) {
        self.lock().closed = true;
        self.changed.notify_all();
    }

    /// Waits for the next job. `None` once the queue is closed and empty.
    pub(crate) fn next(&self) -> Option<Job> {
        let mut state = self.lock();

        loop {
            if let Some(job) = state.take() {
                return Some(job);
            }

            if state.closed {
                return None;
            }

            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

impl State {
    fn take(&mut self) -> Option<Job> {
        let background_is_due = self.foreground_run >= FOREGROUND_RUN || self.foreground.is_empty();

        if background_is_due && let Some(job) = self.background.pop_front() {
            self.foreground_run = 0;
            return Some(job);
        }

        // Counted only while a background job is kept waiting, so one that has
        // just arrived still lets a full run go first.
        self.foreground_run = if self.background.is_empty() {
            0
        } else {
            self.foreground_run + 1
        };

        self.foreground.pop_front()
    }
}
