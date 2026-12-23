//! Which messages of the open conversation are expanded, and which one is selected: the one that
//! replies, copying and the message shortcuts are about.

use kisa_contracts::MessageId;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// How long a message takes to slide open or shut.
pub const FOLD: Duration = Duration::from_millis(200);
/// When that is over for certain. Its first frame comes a little after the change, and so does its
/// last.
pub const FOLDED: Duration = Duration::from_millis(250);

#[derive(Default)]
pub struct Conversation {
    expanded: HashSet<MessageId>,
    /// Collapsed, and still on screen until they have slid shut. With the change that did it.
    closing: HashMap<MessageId, u64>,
    changes: u64,
    /// When the reader last expanded each.
    opened_at: HashMap<MessageId, Instant>,
    /// Opened last without sliding, because the page went to it.
    at_once: Option<MessageId>,
    /// `None` only while there are no messages.
    selected: Option<MessageId>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Next,
    Previous,
}

impl Conversation {
    pub fn is_expanded(&self, id: &MessageId) -> bool {
        self.expanded.contains(id)
    }

    /// Whether anything of it is to be seen under its header.
    pub fn is_unfolded(&self, id: &MessageId) -> bool {
        self.is_expanded(id) || self.closing.contains_key(id)
    }

    pub fn is_at_once(&self, id: &MessageId) -> bool {
        self.at_once.as_ref() == Some(id)
    }

    /// Whether it is still sliding open.
    pub fn is_opening(&self, id: &MessageId) -> bool {
        let opened_at = self.opened_at.get(id);
        opened_at.is_some_and(|at| at.elapsed() < FOLDED)
    }

    /// The change that messages are sliding shut after, for [`Self::closed`].
    pub fn closing(&self) -> Option<u64> {
        let is_latest = self.closing.values().any(|change| *change == self.changes);
        is_latest.then_some(self.changes)
    }

    /// What `change` collapsed has slid shut. Answers whether that was still going on.
    pub fn closed(&mut self, change: u64) -> bool {
        let before = self.closing.len();
        self.closing.retain(|_, of| *of != change);
        self.closing.len() < before
    }

    pub fn is_selected(&self, id: &MessageId) -> bool {
        self.selected.as_ref() == Some(id)
    }

    pub fn selected(&self) -> Option<&MessageId> {
        self.selected.as_ref()
    }

    /// Expands a message and selects it, at once.
    pub fn open(&mut self, id: &MessageId) {
        self.closing.remove(id);
        self.opened_at.remove(id);
        self.expanded.insert(id.clone());
        self.at_once = Some(id.clone());
        self.selected = Some(id.clone());
    }

    /// Lets it slide open.
    fn expand(&mut self, id: &MessageId) {
        self.closing.remove(id);
        if self.expanded.insert(id.clone()) {
            self.opened_at.insert(id.clone(), Instant::now());
        }
    }

    /// Answers whether that changed anything.
    pub fn select(&mut self, id: &MessageId) -> bool {
        let is_new = !self.is_selected(id);
        if is_new {
            self.selected = Some(id.clone());
        }
        is_new
    }

    pub fn toggle(&mut self, id: &MessageId) {
        self.changes += 1;
        self.at_once = None;
        if self.expanded.remove(id) {
            self.closing.insert(id.clone(), self.changes);
        } else {
            self.expand(id);
        }
        self.selected = Some(id.clone());
    }

    /// Collapses all messages if every one is expanded, and expands them all otherwise.
    pub fn toggle_all(&mut self, ids: &[MessageId]) {
        self.at_once = None;
        if ids.iter().all(|id| self.expanded.contains(id)) {
            self.changes += 1;
            let closing = self.expanded.drain().map(|id| (id, self.changes));
            self.closing.extend(closing);
        } else {
            ids.iter().for_each(|id| self.expand(id));
        }
    }

    /// The conversation now holds these messages. New ones stay collapsed, so that mail that arrives
    /// moves nothing the reader looks at. The latest opens when the selected one is gone, and when
    /// the conversation is shown for the first time.
    pub fn reconcile(&mut self, ids: &[MessageId]) {
        self.expanded.retain(|id| ids.contains(id));
        self.closing.retain(|id, _| ids.contains(id));
        self.opened_at.retain(|id, _| ids.contains(id));
        if self.selected.as_ref().is_some_and(|id| ids.contains(id)) {
            return;
        }
        self.selected = None;
        if let Some(latest) = ids.last() {
            self.open(latest);
        }
    }

    /// The message the keyboard goes to. `None` when it would stay where it is, with that message
    /// open already.
    pub fn neighbour(&self, ids: &[MessageId], step: Step) -> Option<MessageId> {
        let selected = self.selected.as_ref()?;
        let at = ids.iter().position(|id| id == selected)?;
        let to = match step {
            Step::Next => (at + 1).min(ids.len() - 1),
            Step::Previous => at.saturating_sub(1),
        };
        (to != at || !self.is_expanded(selected)).then(|| ids[to].clone())
    }
}
