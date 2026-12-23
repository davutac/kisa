//! Where copies were before Trash or Report spam took them.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, MutexGuard, PoisonError};

use kisa_mail::ids::{AccountId, MessageId};
use kisa_mail::store::{CopyOrigin, TakenCopies};

/// Messages remembered per account. Every message Trash or Report spam takes outside Gmail has an
/// entry until its Undo consumes it, so this bounds what a session of trashing without undoing
/// leaves behind. The oldest go first, and a restore of one of those goes to the Inbox: so does the
/// oldest part of one bulk Trash of more messages than this.
const MAX_REMEMBERED_MESSAGES: usize = 10_000;

/// One path per copy, by account and message, with the mailbox they were moved into. Only Undo
/// reads it, seconds after the move, so it lives in memory rather than SQLite; a restore it cannot
/// answer goes to the Inbox, as one after a restart does.
#[derive(Default)]
pub(super) struct CopyOrigins(Mutex<HashMap<AccountId, Remembered>>);

#[derive(Default)]
struct Remembered {
    /// Each with its place in `order`.
    taken: HashMap<MessageId, (u64, TakenCopies)>,
    /// Oldest first.
    order: BTreeMap<u64, MessageId>,
    next: u64,
}

impl CopyOrigins {
    fn accounts(&self) -> MutexGuard<'_, HashMap<AccountId, Remembered>> {
        // No code that can panic runs under this lock.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn of(
        &self,
        account_id: &AccountId,
        message_ids: &[MessageId],
    ) -> HashMap<MessageId, TakenCopies> {
        let accounts = self.accounts();
        let Some(remembered) = accounts.get(account_id) else {
            return HashMap::new();
        };

        message_ids
            .iter()
            .filter_map(|id| {
                let (_, taken) = remembered.taken.get(id)?;

                Some((id.clone(), taken.clone()))
            })
            .collect()
    }

    /// Forgets what was remembered of every message in `moved`, then remembers `origins`.
    pub(super) fn remember(
        &self,
        account_id: &AccountId,
        moved: &[MessageId],
        origins: &[CopyOrigin],
        held_in: &str,
    ) {
        let mut accounts = self.accounts();
        let remembered = accounts.entry(account_id.clone()).or_default();

        for message_id in moved {
            remembered.forget(message_id);
        }

        for origin in origins {
            remembered.add(origin, held_in);
        }

        while remembered.taken.len() > MAX_REMEMBERED_MESSAGES
            && let Some((_, oldest)) = remembered.order.pop_first()
        {
            remembered.taken.remove(&oldest);
        }

        if remembered.taken.is_empty() {
            accounts.remove(account_id);
        }
    }

    pub(super) fn forget_account(&self, account_id: &AccountId) {
        self.accounts().remove(account_id);
    }
}

impl Remembered {
    fn forget(&mut self, message_id: &MessageId) {
        if let Some((place, _)) = self.taken.remove(message_id) {
            self.order.remove(&place);
        }
    }

    fn add(&mut self, origin: &CopyOrigin, held_in: &str) {
        let (_, taken) = self
            .taken
            .entry(origin.message_id.clone())
            .or_insert_with(|| {
                let place = self.next;
                self.next += 1;
                self.order.insert(place, origin.message_id.clone());

                (
                    place,
                    TakenCopies {
                        held_in: String::new(),
                        origins: Vec::new(),
                    },
                )
            });
        held_in.clone_into(&mut taken.held_in);
        taken.origins.push(origin.mailbox_path.clone());
    }
}
