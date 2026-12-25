//! The store as the engine sees it.

use std::collections::{HashMap, HashSet};

use kisa_mail::ids::{AccountId, LabelId, MessageId, SystemLabel, ThreadId, Uid};
use kisa_mail::store::{
    BodyCandidate, BodyCandidateQuery, CopyOrigin, LabelRename, LocationChange, MailAccount,
    MailStore, MailboxBatch, MailboxCounts, MailboxProgress, MailboxRecord, MessageBodies,
    StoredAttachment, TakenCopies, ThreadChanges, ThreadLocation, UserLabel,
};
use kisa_mail::{Fut, MailError};

use super::rows::sort_labels;
use super::{BodyState, Cache, CachedCopy, CachedMessage, MemoryStore, NewFlags};

type Answer<'a, T> = Fut<'a, Result<T, MailError>>;

fn answer<'a, T: Send + 'a>(value: T) -> Answer<'a, T> {
    Box::pin(std::future::ready(Ok(value)))
}

/// `path` moved from `from` to `to`, when it is `from` or under it.
fn moved(path: &str, from: &str, to: &str, separator: &str) -> Option<String> {
    let rest = path.strip_prefix(from)?;

    (rest.is_empty() || rest.starts_with(separator)).then(|| format!("{to}{rest}"))
}

fn same_set(left: &[String], right: &[String]) -> bool {
    let left: HashSet<&String> = left.iter().collect();

    left == right.iter().collect()
}

fn renamed_label(label_id: &LabelId, rename: &LabelRename) -> Option<LabelId> {
    moved(
        label_id.as_str(),
        rename.from.id.as_str(),
        rename.to.id.as_str(),
        "/",
    )
    .map(|id| LabelId::new(id).expect("a renamed label keeps an id"))
}

impl Cache {
    fn apply_batch(&mut self, batch: MailboxBatch) -> ThreadChanges {
        let mut previous = Vec::new();
        let mut arrived = Vec::new();

        for metadata in batch.messages {
            self.writes += 1;

            if let Some(known) = self.messages.get_mut(&metadata.message_id) {
                previous.push(known.metadata.thread_id.clone());
                known.metadata = metadata;
            } else {
                arrived.push(metadata.message_id.clone());
                self.messages.insert(
                    metadata.message_id.clone(),
                    CachedMessage {
                        body: BodyState::None,
                        html: None,
                        label_ids: Vec::new(),
                        metadata,
                        structure: None,
                        text: None,
                    },
                );
            }
        }

        let message_ids = batch
            .locations
            .iter()
            .map(|location| location.message_id.clone())
            .collect();

        for mut location in batch.locations {
            self.writes += 1;
            location.label_ids = sort_labels(location.label_ids);
            self.copies.insert(
                (batch.path.clone(), location.uid),
                CachedCopy {
                    location,
                    path: batch.path.clone(),
                    uid_validity: batch.uid_validity,
                },
            );
        }

        let changes = self.recompute(message_ids, previous);
        self.save_progress(
            &batch.path,
            &MailboxProgress {
                uid_validity: Some(batch.uid_validity),
                ..batch.progress
            },
        );

        ThreadChanges { arrived, ..changes }
    }

    /// Only a copy whose flags or labels differ counts as changed: a server reports every copy
    /// whose mod-sequence moved, Kisa's own changes among them.
    fn apply_changes(&mut self, path: &str, changes: Vec<LocationChange>) -> Vec<MessageId> {
        // A copy reported twice ends as its last report says.
        let by_uid: HashMap<Uid, NewFlags> = changes
            .into_iter()
            .map(|change| {
                let label_ids = sort_labels(change.label_ids.clone());
                (change.uid, NewFlags { change, label_ids })
            })
            .collect();
        let mut touched = Vec::new();

        for (uid, NewFlags { change, label_ids }) in by_uid {
            let Some(copy) = self.copies.get_mut(&(path.to_owned(), uid)) else {
                continue;
            };
            let location = &mut copy.location;
            let differs =
                !same_set(&location.flags, &change.flags) || location.label_ids != label_ids;

            if differs {
                location.flags = change.flags;
                location.label_ids = label_ids;
                touched.push(location.message_id.clone());
            }

            if differs || location.modseq != change.modseq {
                location.modseq = change.modseq;
                self.writes += 1;
            }
        }

        touched
    }

    fn locations(&self, wanted: impl Fn(&ThreadLocation) -> bool) -> Vec<ThreadLocation> {
        self.copies
            .values()
            .filter_map(|copy| {
                let message = self.messages.get(&copy.location.message_id)?;

                Some(ThreadLocation {
                    flags: copy.location.flags.clone(),
                    label_ids: copy.location.label_ids.clone(),
                    mailbox_path: copy.path.clone(),
                    message_id: copy.location.message_id.clone(),
                    thread_id: message.metadata.thread_id.clone(),
                    uid: copy.location.uid,
                    uid_validity: copy.uid_validity,
                })
            })
            .filter(wanted)
            .collect()
    }

    /// Newest first, each with the copy that has the lowest UID.
    fn candidates(&self, wanted: impl Fn(&CachedMessage) -> bool) -> Vec<BodyCandidate> {
        let mut candidates: Vec<BodyCandidate> = self
            .messages
            .values()
            .filter(|message| wanted(message))
            .filter_map(|message| {
                let id = &message.metadata.message_id;
                let copy = self
                    .copies
                    .values()
                    .filter(|copy| copy.location.message_id == *id)
                    .min_by_key(|copy| copy.location.uid)?;

                Some(BodyCandidate {
                    mailbox_path: copy.path.clone(),
                    message_id: id.clone(),
                    received_at: message.metadata.received_at,
                    size: message.metadata.size,
                    uid: copy.location.uid,
                    uid_validity: copy.uid_validity,
                })
            })
            .collect();
        candidates.sort_by_key(|candidate| std::cmp::Reverse(candidate.received_at));

        candidates
    }

    fn replace_mailboxes(
        &mut self,
        mailboxes: Vec<MailboxRecord>,
        labels: Vec<UserLabel>,
    ) -> ThreadChanges {
        let mut known = std::mem::take(&mut self.mailboxes);
        let mut read = HashSet::new();

        for listed in mailboxes {
            if listed.synced {
                read.insert(listed.path.clone());
            }

            // A mailbox the dialect stops reading starts over if it returns.
            let record = match known.remove(&listed.path).filter(|_| listed.synced) {
                Some(progress) => MailboxRecord {
                    delimiter: listed.delimiter,
                    role: listed.role,
                    selectable: listed.selectable,
                    synced: listed.synced,
                    ..progress
                },
                None => listed,
            };
            self.mailboxes.insert(record.path.clone(), record);
        }

        self.labels = labels;
        let affected = self.drop_copies(|path, _| !read.contains(path));

        self.recompute(affected, Vec::new())
    }

    fn rename_label(&mut self, rename: &LabelRename) -> ThreadChanges {
        let separator = match rename.delimiter.as_str() {
            "" => "/",
            delimiter => delimiter,
        };
        let new_path = |path: &str| moved(path, &rename.from.path, &rename.to.path, separator);

        self.mailboxes = std::mem::take(&mut self.mailboxes)
            .into_values()
            .map(|mut record| {
                record.path = new_path(&record.path).unwrap_or(record.path);
                (record.path.clone(), record)
            })
            .collect();
        let mut relabelled = Vec::new();
        self.copies = std::mem::take(&mut self.copies)
            .into_values()
            .map(|mut copy| {
                copy.path = new_path(&copy.path).unwrap_or(copy.path);

                for label_id in &mut copy.location.label_ids {
                    if let Some(renamed) = renamed_label(label_id, rename) {
                        *label_id = renamed;
                        relabelled.push(copy.location.message_id.clone());
                    }
                }

                ((copy.path.clone(), copy.location.uid), copy)
            })
            .collect();

        for label in &mut self.labels {
            if let Some(renamed) = renamed_label(&label.id, rename) {
                label.id = renamed;
                label.path = new_path(&label.path).unwrap_or_else(|| label.path.clone());
            }
        }

        self.recompute(relabelled, Vec::new())
    }
}

impl MailStore for MemoryStore {
    fn apply_location_changes<'a>(
        &'a self,
        account_id: &'a AccountId,
        path: &'a str,
        changes: Vec<LocationChange>,
        progress: MailboxProgress,
    ) -> Answer<'a, ThreadChanges> {
        answer(self.with(account_id, |cache| {
            let touched = cache.apply_changes(path, changes);
            let result = cache.recompute(touched, Vec::new());
            cache.save_progress(path, &progress);

            result
        }))
    }

    fn apply_mailbox_batch<'a>(
        &'a self,
        account_id: &'a AccountId,
        batch: MailboxBatch,
    ) -> Answer<'a, ThreadChanges> {
        answer(self.with(account_id, |cache| cache.apply_batch(batch)))
    }

    fn body_candidates<'a>(
        &'a self,
        account_id: &'a AccountId,
        query: BodyCandidateQuery,
    ) -> Answer<'a, Vec<BodyCandidate>> {
        answer(self.with(account_id, |cache| {
            let mut candidates = cache.candidates(|message| {
                let metadata = &message.metadata;

                message.body == BodyState::None
                    && query
                        .received_after
                        .is_none_or(|after| metadata.received_at >= after)
                    && query
                        .message_ids
                        .as_ref()
                        .is_none_or(|ids| ids.contains(&metadata.message_id))
            });
            candidates.truncate(query.limit as usize);

            candidates
        }))
    }

    fn clear_account<'a>(&'a self, account_id: &'a AccountId) -> Answer<'a, ()> {
        self.accounts().remove(account_id);

        answer(())
    }

    fn collect_orphans<'a>(&'a self, account_id: &'a AccountId) -> Answer<'a, ThreadChanges> {
        answer(self.with(account_id, |cache| {
            let unfinished = cache
                .mailboxes
                .values()
                .any(|record| record.synced && record.skeleton_floor.is_none_or(|floor| floor > 1));

            if unfinished {
                ThreadChanges::default()
            } else {
                cache.drop_messages_without_copies(|_| true)
            }
        }))
    }

    fn copy_origins<'a>(
        &'a self,
        account_id: &'a AccountId,
        message_ids: &'a [MessageId],
    ) -> Fut<'a, HashMap<MessageId, TakenCopies>> {
        let origins = self.origins.lock().expect("no test panics holding it");
        let mut taken = origins.get(account_id).cloned().unwrap_or_default();
        taken.retain(|message_id, _| message_ids.contains(message_id));

        Box::pin(std::future::ready(taken))
    }

    fn find_attachment<'a>(
        &'a self,
        account_id: &'a AccountId,
        message_id: &'a MessageId,
        section: &'a str,
    ) -> Answer<'a, Option<StoredAttachment>> {
        answer(self.with(account_id, |cache| {
            let structure = cache.messages.get(message_id)?.structure.as_ref()?;
            let part = structure
                .attachments
                .iter()
                .find(|part| part.section == section)?;
            let copy = cache
                .copies
                .values()
                .find(|copy| copy.location.message_id == *message_id)?;

            Some(StoredAttachment {
                encoding: part.encoding.clone(),
                filename: part.filename.clone(),
                mailbox_path: copy.path.clone(),
                media_type: part.mime_type.clone(),
                section: part.section.clone(),
                size: part.size,
                uid: copy.location.uid,
                uid_validity: copy.uid_validity,
            })
        }))
    }

    fn forget_copy_origins<'a>(
        &'a self,
        account_id: &'a AccountId,
        message_ids: &'a [MessageId],
    ) -> Fut<'a, ()> {
        self.remember_copy_origins(account_id, message_ids, &[], "")
    }

    fn get_account<'a>(&'a self, _account_id: &'a AccountId) -> Answer<'a, Option<MailAccount>> {
        panic!("none of these rules look the account up")
    }

    fn get_mailboxes<'a>(&'a self, account_id: &'a AccountId) -> Answer<'a, Vec<MailboxRecord>> {
        answer(self.mailboxes(account_id))
    }

    fn location_uids<'a>(
        &'a self,
        account_id: &'a AccountId,
        path: &'a str,
        from: Option<Uid>,
    ) -> Answer<'a, Vec<Uid>> {
        let mut uids = self.uids_in(account_id, path);
        uids.retain(|uid| from.is_none_or(|from| *uid >= from));

        answer(uids)
    }

    fn mailbox_counts<'a>(
        &'a self,
        account_id: &'a AccountId,
        path: &'a str,
    ) -> Answer<'a, MailboxCounts> {
        answer(self.with(account_id, |cache| {
            let mut counts = MailboxCounts::default();

            for copy in cache.copies.values().filter(|copy| copy.path == path) {
                let labels = &copy.location.label_ids;
                counts.copies += 1;
                counts.unread += u32::from(labels.iter().any(|id| *id == SystemLabel::Unread));
            }

            counts
        }))
    }

    fn relist_hidden<'a>(&'a self, _account_id: &'a AccountId) -> Answer<'a, ThreadChanges> {
        panic!("relisting repairs rows only the SQLite store ever wrote")
    }

    fn remember_copy_origins<'a>(
        &'a self,
        account_id: &'a AccountId,
        moved: &'a [MessageId],
        origins: &'a [CopyOrigin],
        held_in: &'a str,
    ) -> Fut<'a, ()> {
        let mut accounts = self.origins.lock().expect("no test panics holding it");
        let remembered = accounts.entry(account_id.clone()).or_default();
        remembered.retain(|message_id, _| !moved.contains(message_id));

        for origin in origins {
            let taken = remembered
                .entry(origin.message_id.clone())
                .or_insert_with(|| TakenCopies {
                    held_in: held_in.to_owned(),
                    origins: Vec::new(),
                });
            taken.origins.push(origin.mailbox_path.clone());
        }

        Box::pin(std::future::ready(()))
    }

    fn remove_label<'a>(
        &'a self,
        account_id: &'a AccountId,
        label_id: &'a LabelId,
    ) -> Answer<'a, ThreadChanges> {
        answer(self.with(account_id, |cache| {
            let mut relabelled = Vec::new();

            for copy in cache.copies.values_mut() {
                let labels = &mut copy.location.label_ids;

                if labels.contains(label_id) {
                    labels.retain(|id| id != label_id);
                    relabelled.push(copy.location.message_id.clone());
                }
            }

            cache.labels.retain(|label| label.id != *label_id);

            cache.recompute(relabelled, Vec::new())
        }))
    }

    fn remove_locations<'a>(
        &'a self,
        account_id: &'a AccountId,
        path: &'a str,
        uids: Vec<Uid>,
    ) -> Answer<'a, ThreadChanges> {
        answer(self.with(account_id, |cache| {
            let affected = cache.drop_copies(|held_in, uid| held_in == path && uids.contains(&uid));

            cache.recompute(affected, Vec::new())
        }))
    }

    fn remove_messages_without_copies<'a>(
        &'a self,
        account_id: &'a AccountId,
        message_ids: Vec<MessageId>,
    ) -> Answer<'a, ThreadChanges> {
        answer(self.with(account_id, |cache| {
            cache.drop_messages_without_copies(|id| message_ids.contains(id))
        }))
    }

    fn rename_label<'a>(
        &'a self,
        account_id: &'a AccountId,
        rename: LabelRename,
    ) -> Answer<'a, ThreadChanges> {
        answer(self.with(account_id, |cache| cache.rename_label(&rename)))
    }

    fn replace_mailboxes<'a>(
        &'a self,
        account_id: &'a AccountId,
        mailboxes: Vec<MailboxRecord>,
        labels: Vec<UserLabel>,
    ) -> Answer<'a, ThreadChanges> {
        answer(self.with(account_id, |cache| {
            cache.replace_mailboxes(mailboxes, labels)
        }))
    }

    fn reset_mailbox<'a>(
        &'a self,
        account_id: &'a AccountId,
        path: &'a str,
        progress: MailboxProgress,
    ) -> Answer<'a, ThreadChanges> {
        answer(self.with(account_id, |cache| {
            let affected = cache.drop_copies_in(path);
            let changes = cache.recompute(affected, Vec::new());

            if let Some(record) = cache.mailboxes.get_mut(path) {
                record.flag_cursor = None;
                record.label_cursor = None;
            }

            cache.save_progress(path, &progress);

            changes
        }))
    }

    fn save_bodies<'a>(
        &'a self,
        account_id: &'a AccountId,
        bodies: Vec<MessageBodies>,
    ) -> Answer<'a, ThreadChanges> {
        answer(self.with(account_id, |cache| {
            let mut threads = Vec::new();

            for body in bodies {
                if let Some(message) = cache.messages.get_mut(&body.message_id) {
                    message.body = if body.failed {
                        BodyState::Failed
                    } else {
                        BodyState::Ready
                    };
                    message.html = body.html;
                    message.text = body.text;
                    message.structure = body.structure;
                    threads.push(message.metadata.thread_id.clone());
                }
            }

            cache.recompute_threads(threads)
        }))
    }

    fn thread_body_candidates<'a>(
        &'a self,
        account_id: &'a AccountId,
        thread_id: &'a ThreadId,
    ) -> Answer<'a, Vec<BodyCandidate>> {
        answer(self.with(account_id, |cache| {
            cache.candidates(|message| {
                message.metadata.thread_id == *thread_id && message.body != BodyState::Ready
            })
        }))
    }

    fn thread_locations<'a>(
        &'a self,
        account_id: &'a AccountId,
        thread_ids: &'a [ThreadId],
    ) -> Answer<'a, Vec<ThreadLocation>> {
        answer(self.with(account_id, |cache| {
            cache.locations(|copy| thread_ids.contains(&copy.thread_id))
        }))
    }

    fn message_locations<'a>(
        &'a self,
        account_id: &'a AccountId,
        message_ids: &'a [MessageId],
    ) -> Answer<'a, Vec<ThreadLocation>> {
        answer(self.with(account_id, |cache| {
            cache.locations(|copy| message_ids.contains(&copy.message_id))
        }))
    }

    fn uid_window_start<'a>(
        &'a self,
        account_id: &'a AccountId,
        path: &'a str,
        below: Uid,
        count: u32,
    ) -> Answer<'a, Option<Uid>> {
        let mut uids = self.uids_in(account_id, path);
        uids.retain(|uid| *uid < below);
        let first = uids.len().saturating_sub(count as usize);

        answer(uids.get(first).copied())
    }
}
