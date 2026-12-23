//! Which messages of the open conversation are expanded, and which one is selected: the one that
//! replies, copying and the message shortcuts are about.

use kisa_contracts::MessageId;
use std::collections::HashSet;

#[derive(Default)]
pub struct Conversation {
    expanded: HashSet<MessageId>,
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

    pub fn is_selected(&self, id: &MessageId) -> bool {
        self.selected.as_ref() == Some(id)
    }

    pub fn selected(&self) -> Option<&MessageId> {
        self.selected.as_ref()
    }

    /// Expands a message and selects it.
    pub fn open(&mut self, id: &MessageId) {
        self.expanded.insert(id.clone());
        self.selected = Some(id.clone());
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
        if !self.expanded.remove(id) {
            self.expanded.insert(id.clone());
        }
        self.selected = Some(id.clone());
    }

    /// Collapses all messages if every one is expanded, and expands them all otherwise.
    pub fn toggle_all(&mut self, ids: &[MessageId]) {
        if ids.iter().all(|id| self.expanded.contains(id)) {
            self.expanded.clear();
        } else {
            self.expanded = ids.iter().cloned().collect();
        }
    }

    /// The conversation now holds these messages. New ones stay collapsed, so that mail that arrives
    /// moves nothing the reader looks at. The latest opens when the selected one is gone, and when
    /// the conversation is shown for the first time.
    pub fn reconcile(&mut self, ids: &[MessageId]) {
        self.expanded.retain(|id| ids.contains(id));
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
