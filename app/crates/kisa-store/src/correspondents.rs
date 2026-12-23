//! Address suggestions for composing, from everyone the cached mail names.
//!
//! The list lives in memory, one snapshot per account, so completion answers without the database.
//! A snapshot is read once and then kept up to date by the mail store, which reports each batch it
//! has committed.

mod load;
mod snapshot;

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::{Mutex, MutexGuard, PoisonError};

use kisa_contracts::{AccountId, AddressRole, SenderSuggestion, SenderSuggestionRequest};
use kisa_db::{Db, StoreError};
use kisa_mail::ids::SystemLabel;
use kisa_mail::listing::Labelled;
use kisa_mail::store::{MailAddress, MailboxBatch};
use kisa_text::address_match::{is_address_match, rank_address_matches, to_address_query};

use crate::search::{clamp_sender_limit, suggest_senders};
use crate::sql::{Id, query_all};
use load::load_snapshots;
use snapshot::{Snapshot, compare, describe};

const LOAD: &str = "Could not load correspondents";
const WARM: &str = "Could not warm correspondent suggestions";

/// Enough history for useful completion without letting a mailbox full of bulk mail become an
/// unbounded address book.
pub const MAX_CORRESPONDENTS_PER_ACCOUNT: usize = 10_000;

/// The snapshots of every account that has been asked for.
#[derive(Default)]
pub struct CorrespondentCache {
    accounts: Mutex<HashMap<AccountId, Entry>>,
    /// Held for the whole of a load, so two callers do not read the same mailbox at once.
    loading: tokio::sync::Mutex<()>,
}

enum Entry {
    /// Being read from the database. Mail committed meanwhile may be missing from what the read
    /// saw, so it is kept here and added at the end. Adding an address twice changes nothing.
    Loading(Vec<MailAddress>),
    Ready(Snapshot),
}

impl fmt::Debug for CorrespondentCache {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("CorrespondentCache")
    }
}

/// Everyone a batch's messages name. Mail in Spam is left out: its addresses are never offered.
fn people_in(batch: &MailboxBatch) -> Vec<MailAddress> {
    let spam: HashSet<_> = batch
        .locations
        .iter()
        .filter(|location| location.is_in(SystemLabel::Spam))
        .map(|location| &location.message_id)
        .collect();

    batch
        .messages
        .iter()
        .filter(|message| !spam.contains(&message.message_id))
        .flat_map(|message| {
            let recipients = message.to.iter().chain(&message.cc).chain(&message.bcc);

            std::iter::once(message.from.clone()).chain(recipients.map(|address| MailAddress {
                address: address.clone(),
                name: None,
            }))
        })
        .collect()
}

impl CorrespondentCache {
    /// Suggestions for a request of any role. Only composing, the `Correspondent` role, is
    /// answered from memory; the first such request for an account reads its snapshot.
    pub async fn suggest(
        &self,
        db: &Db,
        request: SenderSuggestionRequest,
    ) -> Result<Vec<SenderSuggestion>, StoreError> {
        if request.role != Some(AddressRole::Correspondent) {
            return suggest_senders(db, request).await;
        }

        let limit = clamp_sender_limit(request.limit);
        let query = request.query.unwrap_or_default();

        if let Some(suggestions) = self.cached(&request.account_ids, &query, limit) {
            return Ok(suggestions);
        }

        self.load(db, LOAD, &request.account_ids).await?;

        Ok(self
            .cached(&request.account_ids, &query, limit)
            .unwrap_or_default())
    }

    /// Reads every connected account's snapshot, so that the first completion need not wait.
    pub async fn warm(&self, db: &Db) -> Result<(), StoreError> {
        let accounts = db
            .read(WARM, |connection| {
                query_all(
                    connection,
                    "SELECT account_id FROM mail_accounts",
                    [],
                    |row| row.get(0).map(|Id(account_id)| account_id),
                )
            })
            .await?;

        self.load(db, WARM, &accounts).await
    }

    /// Adds the people new mail names. Call it once the mail is committed, never before: a write
    /// that is rolled back must leave nothing behind.
    pub fn remember_batch(&self, account_id: &AccountId, batch: &MailboxBatch) {
        match self.accounts().get_mut(account_id) {
            Some(Entry::Ready(snapshot)) => snapshot.remember(people_in(batch)),
            Some(Entry::Loading(missed)) => missed.extend(people_in(batch)),
            // A later load reads the database, which has these messages.
            None => {}
        }
    }

    /// Drops an account's snapshot, as when the account is disconnected. A load in progress for
    /// it is dropped too.
    pub fn forget(&self, account_id: &AccountId) {
        self.accounts().remove(account_id);
    }

    /// `None` when an account has not been loaded yet. An empty snapshot is a loaded one.
    fn cached(
        &self,
        account_ids: &[AccountId],
        query: &str,
        limit: usize,
    ) -> Option<Vec<SenderSuggestion>> {
        let accounts = self.accounts();
        let snapshots = distinct(account_ids)
            .into_iter()
            .map(|account_id| match accounts.get(account_id) {
                Some(Entry::Ready(snapshot)) => Some(snapshot),
                Some(Entry::Loading(_)) | None => None,
            })
            .collect::<Option<Vec<_>>>()?;
        let needle = to_address_query(query);

        // Each account's own name for an address decides whether it matches there.
        let matches = snapshots
            .into_iter()
            .flat_map(Snapshot::entries)
            .filter(|(_, person)| needle.is_empty() || is_address_match(&needle, describe(person)));
        let mut by_count = merge(matches);
        by_count.sort_by(compare);

        if !needle.is_empty() {
            by_count = rank_address_matches(&needle, by_count, describe);
        }

        by_count.truncate(limit);

        Some(by_count)
    }

    async fn load(
        &self,
        db: &Db,
        what: &'static str,
        account_ids: &[AccountId],
    ) -> Result<(), StoreError> {
        let _turn = self.loading.lock().await;
        let load = Load::begin(self, account_ids);

        if load.account_ids.is_empty() {
            return Ok(());
        }

        let snapshots = load_snapshots(db, what, &load.account_ids).await?;
        load.finish(snapshots);

        Ok(())
    }

    fn accounts(&self) -> MutexGuard<'_, HashMap<AccountId, Entry>> {
        self.accounts.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The accounts one load is reading. However it ends, by failing or by its caller going away, no
/// account is left collecting missed mail for a load that will never finish.
struct Load<'a> {
    correspondents: &'a CorrespondentCache,
    account_ids: Vec<AccountId>,
}

impl<'a> Load<'a> {
    fn begin(correspondents: &'a CorrespondentCache, account_ids: &[AccountId]) -> Self {
        let mut accounts = correspondents.accounts();
        let missing: Vec<AccountId> = distinct(account_ids)
            .into_iter()
            .filter(|account_id| !accounts.contains_key(*account_id))
            .cloned()
            .collect();

        for account_id in &missing {
            accounts.insert(account_id.clone(), Entry::Loading(Vec::new()));
        }

        Self {
            correspondents,
            account_ids: missing,
        }
    }

    fn finish(self, snapshots: HashMap<AccountId, Snapshot>) {
        let mut accounts = self.correspondents.accounts();

        for (account_id, mut snapshot) in snapshots {
            // An account forgotten meanwhile has no entry, and must not come back.
            if let Some(entry) = accounts.get_mut(&account_id)
                && let Entry::Loading(missed) = entry
            {
                snapshot.remember(std::mem::take(missed));
                *entry = Entry::Ready(snapshot);
            }
        }
    }
}

impl Drop for Load<'_> {
    fn drop(&mut self) {
        let mut accounts = self.correspondents.accounts();

        for account_id in &self.account_ids {
            if matches!(accounts.get(account_id), Some(Entry::Loading(_))) {
                accounts.remove(account_id);
            }
        }
    }
}

fn distinct(account_ids: &[AccountId]) -> Vec<&AccountId> {
    let mut seen = HashSet::new();

    account_ids
        .iter()
        .filter(|account_id| seen.insert(*account_id))
        .collect()
}

/// One suggestion per address, counting its mail in every account.
fn merge<'a>(
    people: impl Iterator<Item = (&'a str, &'a SenderSuggestion)>,
) -> Vec<SenderSuggestion> {
    let mut merged: Vec<SenderSuggestion> = Vec::new();
    let mut positions: HashMap<&str, usize> = HashMap::new();

    for (key, person) in people {
        match positions.get(key) {
            Some(position) => {
                let existing = &mut merged[*position];
                existing.message_count =
                    existing.message_count.saturating_add(person.message_count);

                if existing.name.is_none() {
                    existing.name.clone_from(&person.name);
                }
            }
            None => {
                positions.insert(key, merged.len());
                merged.push(person.clone());
            }
        }
    }

    merged
}
