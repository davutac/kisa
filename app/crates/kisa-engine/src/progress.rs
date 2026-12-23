//! How far each account's mail is indexed.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use kisa_contracts::{EpochMs, IndexProgress, IndexStatus, KisaEvent};
use kisa_db::{Db, StoreError};
use kisa_mail::MailError;
use kisa_mail::ids::AccountId;
use kisa_store::sql::{Count, to_mail_error};
use tokio::time::Instant;

use crate::Engine;

const PUBLISH_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(crate) struct Progress(Mutex<Known>);

#[derive(Default)]
struct Known {
    /// In the order the accounts first had any.
    latest: Vec<IndexProgress>,
    published_at: HashMap<AccountId, Instant>,
}

impl Progress {
    fn known(&self) -> MutexGuard<'_, Known> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Engine {
    pub fn index_progress(&self) -> Vec<IndexProgress> {
        self.0.progress.known().latest.clone()
    }

    /// At most once a second for each account, unless `force`.
    pub(crate) async fn publish_progress(
        &self,
        account_id: &AccountId,
        force: bool,
    ) -> Result<(), MailError> {
        {
            let mut known = self.0.progress.known();
            let now = Instant::now();
            let last = known.published_at.get(account_id);

            if !force && last.is_some_and(|last| now - *last < PUBLISH_INTERVAL) {
                return Ok(());
            }

            known.published_at.insert(account_id.clone(), now);
        }

        let mut progress = read_index_progress(self.db(), account_id)
            .await
            .map_err(to_mail_error)?;
        // Held until the event is sent, so that events arrive in the order of what they say.
        let mut known = self.0.progress.known();

        // Asked now, not before: the loop may have moved on while the counts were read.
        let Some(worker) = self.worker(account_id) else {
            return Ok(());
        };
        progress.status = worker.index_status().unwrap_or(progress.status);

        match known
            .latest
            .iter_mut()
            .find(|entry| entry.account_id == *account_id)
        {
            Some(entry) => *entry = progress,
            None => known.latest.push(progress),
        }

        self.send_index_progress(&known);

        Ok(())
    }

    pub(crate) fn forget_progress(&self, account_id: &AccountId) {
        let mut known = self.0.progress.known();
        known.published_at.remove(account_id);
        known.latest.retain(|entry| entry.account_id != *account_id);
        self.send_index_progress(&known);
    }

    /// Every account in one event: the UI replaces its list with what arrives, so one that named a
    /// single account would drop the others.
    fn send_index_progress(&self, known: &Known) {
        self.send(KisaEvent::IndexProgressChanged(known.latest.clone()));
    }
}

/// What an account's rows say of its progress.
#[derive(Clone, Copy, Debug)]
struct Counts {
    estimated_messages: u64,
    oldest_indexed_at: Option<EpochMs>,
    pending_bodies: u64,
    total_messages: u64,
    unfinished_mailboxes: u64,
}

async fn read_index_progress(db: &Db, account_id: &AccountId) -> Result<IndexProgress, StoreError> {
    let id = account_id.clone();
    let counts = db
        .read("Could not read indexing progress", move |connection| {
            let (oldest_indexed_at, Count(pending_bodies), Count(total_messages)) = connection
                .prepare_cached(
                    "SELECT min(received_at), coalesce(sum(body_state = 'none'), 0), count(*)
                     FROM mail_messages WHERE account_id = ?1",
                )?
                .query_row([id.as_str()], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })?;
            let (Count(estimated_messages), Count(unfinished_mailboxes)) = connection
                .prepare_cached(
                    "SELECT coalesce(sum(message_count), 0),
                            coalesce(sum(skeleton_floor IS NULL OR skeleton_floor > 1), 0)
                     FROM mail_mailboxes WHERE account_id = ?1 AND synced = 1",
                )?
                .query_row([id.as_str()], |row| Ok((row.get(0)?, row.get(1)?)))?;

            Ok(Counts {
                estimated_messages,
                oldest_indexed_at,
                pending_bodies,
                total_messages,
                unfinished_mailboxes,
            })
        })
        .await?;

    Ok(to_index_progress(account_id.clone(), counts))
}

/// A body the background gave up on counts as done: only opening its conversation tries it again,
/// so counting it as pending would leave the index running for ever.
fn to_index_progress(account_id: AccountId, counts: Counts) -> IndexProgress {
    IndexProgress {
        account_id,
        error: None,
        estimated_messages: Some(counts.estimated_messages.max(counts.total_messages)),
        estimated_threads: None,
        indexed_messages: counts.total_messages - counts.pending_bodies,
        indexed_threads: 0,
        oldest_indexed_at: counts.oldest_indexed_at,
        status: if counts.unfinished_mailboxes == 0 && counts.pending_bodies == 0 {
            IndexStatus::Complete
        } else {
            IndexStatus::Running
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_complete_once_no_text_is_pending_and_every_mailbox_is_walked() {
        let done = Counts {
            estimated_messages: 10,
            oldest_indexed_at: Some(5),
            pending_bodies: 0,
            total_messages: 10,
            unfinished_mailboxes: 0,
        };
        let progress = |counts| {
            let account_id = AccountId::new("me@example.com").expect("a valid id");
            let progress = to_index_progress(account_id, counts);

            (progress.indexed_messages, progress.status)
        };

        assert_eq!(progress(done), (10, IndexStatus::Complete));
        assert_eq!(
            progress(Counts {
                pending_bodies: 2,
                ..done
            }),
            (8, IndexStatus::Running)
        );
        assert_eq!(
            progress(Counts {
                unfinished_mailboxes: 1,
                ..done
            }),
            (10, IndexStatus::Running)
        );
    }
}
