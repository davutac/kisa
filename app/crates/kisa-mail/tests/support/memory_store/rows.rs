//! How a write of copies reaches the messages and conversations they belong to.

use std::collections::{HashMap, HashSet};

use kisa_mail::ids::{LabelId, MessageId, SystemLabel, ThreadId};
use kisa_mail::listing::{Labelled, conversation_places, labels_of_copies, listed_messages};
use kisa_mail::store::{LabelCursorUpdate, MailboxProgress, ThreadChanges};
use kisa_text::collate::locale_compare;

use super::{Cache, ThreadRow};

const SYSTEM_LABEL_ORDER: [SystemLabel; 8] = [
    SystemLabel::Inbox,
    SystemLabel::Unread,
    SystemLabel::Starred,
    SystemLabel::Important,
    SystemLabel::Sent,
    SystemLabel::Draft,
    SystemLabel::Spam,
    SystemLabel::Trash,
];

/// System labels first in a fixed order, then user labels by name, each once.
pub(super) fn sort_labels(mut labels: Vec<LabelId>) -> Vec<LabelId> {
    let rank = |label: &LabelId| {
        SYSTEM_LABEL_ORDER
            .iter()
            .position(|system| label == system)
            .unwrap_or(usize::MAX)
    };
    labels.sort_by(|left, right| {
        rank(left)
            .cmp(&rank(right))
            .then_with(|| locale_compare(left.as_str(), right.as_str()))
    });
    labels.dedup();

    labels
}

impl Cache {
    /// Gives these messages the labels of the copies they are listed by, and rebuilds the rows of
    /// their conversations and of `more`. Every conversation looked at counts as changed.
    pub(super) fn recompute(
        &mut self,
        message_ids: Vec<MessageId>,
        more: Vec<ThreadId>,
    ) -> ThreadChanges {
        let message_ids: HashSet<MessageId> = message_ids.into_iter().collect();
        let mut copies: HashMap<&MessageId, Vec<&Vec<LabelId>>> = HashMap::new();

        for copy in self.copies.values() {
            if message_ids.contains(&copy.location.message_id) {
                let held = copies.entry(&copy.location.message_id).or_default();
                held.push(&copy.location.label_ids);
            }
        }

        let mut threads = more;

        for message_id in &message_ids {
            if let Some(message) = self.messages.get_mut(message_id) {
                let held = copies.get(message_id).map_or(&[][..], Vec::as_slice);
                let labels = sort_labels(labels_of_copies(held));
                threads.push(message.metadata.thread_id.clone());

                if message.label_ids != labels {
                    message.label_ids = labels;
                    self.writes += 1;
                }
            }
        }

        self.recompute_threads(threads)
    }

    pub(super) fn recompute_threads(&mut self, mut thread_ids: Vec<ThreadId>) -> ThreadChanges {
        thread_ids.sort();
        thread_ids.dedup();
        let mut changes = ThreadChanges::default();
        let mut by_thread: HashMap<&ThreadId, Vec<&Vec<LabelId>>> = HashMap::new();

        for message in self.messages.values() {
            let messages = by_thread.entry(&message.metadata.thread_id).or_default();
            messages.push(&message.label_ids);
        }

        for thread_id in thread_ids {
            let Some(messages) = by_thread.get(&thread_id) else {
                if self.threads.remove(&thread_id).is_some() {
                    self.writes += 1;
                    changes.removed.push(thread_id);
                }

                continue;
            };
            let listed = listed_messages(messages);
            let row = ThreadRow {
                is_unread: listed.iter().any(|one| one.is_in(SystemLabel::Unread)),
                label_ids: sort_labels(
                    listed
                        .iter()
                        .flat_map(|one| one.label_ids().iter().cloned())
                        .collect(),
                ),
                message_count: listed.len(),
                places: conversation_places(messages),
            };
            self.threads.insert(thread_id.clone(), row);
            self.writes += 1;
            changes.changed.push(thread_id);
        }

        changes
    }

    pub(super) fn save_progress(&mut self, path: &str, progress: &MailboxProgress) {
        let Some(record) = self.mailboxes.get_mut(path) else {
            return;
        };

        record.flag_cursor = progress.flag_cursor.or(record.flag_cursor);
        record.highest_modseq = progress.highest_modseq.or(record.highest_modseq);
        record.message_count = progress.message_count.or(record.message_count);
        record.skeleton_floor = progress.skeleton_floor.or(record.skeleton_floor);
        record.uid_next = progress.uid_next.or(record.uid_next);
        record.uid_validity = progress.uid_validity.or(record.uid_validity);

        match progress.label_cursor {
            LabelCursorUpdate::Keep => {}
            LabelCursorUpdate::Clear => record.label_cursor = None,
            LabelCursorUpdate::Set(uid) => record.label_cursor = Some(uid),
        }
    }

    /// Drops a mailbox's copies and returns the messages they belonged to.
    pub(super) fn drop_copies_in(&mut self, path: &str) -> Vec<MessageId> {
        self.drop_copies(|held_in, _| held_in == path)
    }

    pub(super) fn drop_copies(&mut self, dropped: impl Fn(&str, u32) -> bool) -> Vec<MessageId> {
        let gone: Vec<MessageId> = self
            .copies
            .extract_if(.., |(path, uid), _| dropped(path, *uid))
            .map(|(_, copy)| copy.location.message_id)
            .collect();
        self.writes += gone.len();

        gone
    }

    /// Deletes the messages without any copy that `considered` names.
    pub(super) fn drop_messages_without_copies(
        &mut self,
        considered: impl Fn(&MessageId) -> bool,
    ) -> ThreadChanges {
        let held: HashSet<&MessageId> = self
            .copies
            .values()
            .map(|copy| &copy.location.message_id)
            .collect();
        let threads: Vec<ThreadId> = self
            .messages
            .extract_if(.., |id, _| considered(id) && !held.contains(id))
            .map(|(_, message)| message.metadata.thread_id)
            .collect();
        self.writes += threads.len();

        self.recompute_threads(threads)
    }
}
