//! Go back and Go forward through the sidebar's destinations.
//!
//! A mailbox, a label and Scheduled belong to a scope; Templates and a new email do not, so their
//! entry ignores the scope left underneath. Conversations and Settings are no places: Escape already
//! closes them.

use super::place::{Page, Target, is_same_place};
use kisa_contracts::AccountId;

/// In memory only, and capped so that it never grows with a long session.
const LIMIT: usize = 50;

#[derive(Clone, Debug)]
pub enum Entry {
    Mailbox(Target),
    Scheduled(Option<AccountId>),
    Compose,
    Templates,
}

impl Entry {
    pub fn is_same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Mailbox(one), Self::Mailbox(other)) => {
                one.account_id == other.account_id && is_same_place(&one.place, &other.place)
            }
            (Self::Scheduled(one), Self::Scheduled(other)) => one == other,
            (Self::Compose, Self::Compose) | (Self::Templates, Self::Templates) => true,
            _ => false,
        }
    }

    pub fn page(&self) -> Page {
        match self {
            Self::Mailbox(_) => Page::Mailbox,
            Self::Scheduled(_) => Page::Scheduled,
            Self::Compose => Page::Compose,
            Self::Templates => Page::Templates,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Back,
    Forward,
}

#[derive(Debug)]
pub struct History {
    entries: Vec<Entry>,
    at: usize,
}

impl History {
    pub fn new(place: Entry) -> Self {
        Self {
            entries: vec![place],
            at: 0,
        }
    }

    /// Records what is on screen. A new place drops what lies ahead, as a browser does.
    pub fn record(&mut self, place: Entry) {
        if self.entries[self.at].is_same(&place) {
            return;
        }
        self.entries.truncate(self.at + 1);
        self.entries.push(place);
        if self.entries.len() > LIMIT {
            self.entries.remove(0);
        }
        self.at = self.entries.len() - 1;
    }

    /// The entry a step lands on. Places on screen or no longer there are skipped, so that a button
    /// that looks alive always does something.
    pub fn step(
        &self,
        direction: Direction,
        current: &Entry,
        is_available: impl Fn(&Entry) -> bool,
    ) -> Option<usize> {
        let lands = |at: &usize| {
            let entry = &self.entries[*at];
            is_available(entry) && !entry.is_same(current)
        };
        match direction {
            Direction::Back => (0..self.at).rev().find(lands),
            Direction::Forward => (self.at + 1..self.entries.len()).find(lands),
        }
    }

    /// Moves to an entry [`step`](Self::step) found. Call it before showing the place, so that
    /// showing it records nothing.
    pub fn go(&mut self, at: usize) -> Entry {
        self.at = at.min(self.entries.len() - 1);
        self.entries[self.at].clone()
    }
}
