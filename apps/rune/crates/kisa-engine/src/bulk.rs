//! One action over a selection, which may span accounts.

use std::collections::{HashMap, HashSet};

use kisa_contracts::{BulkOperation, BulkRequest, BulkResult, ThreadId, ThreadKey};
use kisa_mail::ids::AccountId;
use kisa_mail::mutations::{ThreadAction, partition_reportable_threads};

use crate::Engine;
use crate::error::EngineError;

/// Conversations changed together; when they fail the other rounds stand. No more than one event
/// brings up to date, so every conversation of a round reaches the UI changed.
const ROUND_SIZE: usize = 200;

impl Engine {
    /// Changes each account's conversations in rounds, and answers which did not change so the UI
    /// can put them back. Dropping the returned future lets the round under way end, and starts no
    /// other.
    pub async fn bulk_mutate_threads(
        &self,
        request: BulkRequest,
    ) -> Result<BulkResult, EngineError> {
        request.validate().map_err(|_| EngineError::SelectionSize)?;

        let action = to_thread_action(request.operation);
        let mut result = BulkResult::default();

        for (account_id, thread_ids) in by_account(request.threads) {
            for round in thread_ids.chunks(ROUND_SIZE) {
                let changed = self.change_round(&account_id, round, &action).await;

                for thread_id in round {
                    let list = if changed.contains(thread_id) {
                        &mut result.succeeded
                    } else {
                        &mut result.failed
                    };
                    list.push(ThreadKey {
                        account_id: account_id.clone(),
                        thread_id: thread_id.clone(),
                    });
                }
            }
        }

        Ok(result)
    }

    /// The conversations of a round that changed: all it could change, or none.
    async fn change_round(
        &self,
        account_id: &AccountId,
        round: &[ThreadId],
        action: &ThreadAction,
    ) -> HashSet<ThreadId> {
        let changeable = match action {
            // Report spam refuses a conversation of only the user's own mail. Set apart, it fails
            // alone rather than passing as reported because others in the round had mail to move.
            ThreadAction::MoveToSpam => self.reportable(account_id, round).await,
            _ => Ok(round.to_vec()),
        };

        let Ok(changeable) = changeable else {
            return HashSet::new();
        };

        if changeable.is_empty()
            || self
                .act_on_threads(account_id, changeable.clone(), action.clone())
                .await
                .is_err()
        {
            return HashSet::new();
        }

        changeable.into_iter().collect()
    }

    /// Read from the cache alone, so no server is asked about a round with nothing to report.
    async fn reportable(
        &self,
        account_id: &AccountId,
        round: &[ThreadId],
    ) -> Result<Vec<ThreadId>, EngineError> {
        let (id, round) = (account_id.clone(), round.to_vec());

        self.run_account_work(account_id, |engine| async move {
            let split = partition_reportable_threads(engine.store(), &id, &round).await?;

            Ok(split.reportable)
        })
        .await
    }
}

/// Each account's conversations once, in the order selected. Ids are unique only in an account.
fn by_account(threads: Vec<ThreadKey>) -> Vec<(AccountId, Vec<ThreadId>)> {
    let mut groups: Vec<(AccountId, Vec<ThreadId>)> = Vec::new();
    let mut positions: HashMap<AccountId, usize> = HashMap::new();
    let mut seen = HashSet::with_capacity(threads.len());

    for thread in threads {
        if !seen.insert(thread.clone()) {
            continue;
        }

        let position = *positions
            .entry(thread.account_id.clone())
            .or_insert_with(|| {
                groups.push((thread.account_id.clone(), Vec::new()));

                groups.len() - 1
            });
        groups[position].1.push(thread.thread_id);
    }

    groups
}

fn to_thread_action(operation: BulkOperation) -> ThreadAction {
    match operation {
        BulkOperation::SetReadState { is_unread } => ThreadAction::SetRead { read: !is_unread },
        BulkOperation::SetLabel { applied, label_id } => {
            ThreadAction::SetLabel { label_id, applied }
        }
        BulkOperation::Trash => ThreadAction::Trash,
        BulkOperation::MoveToInbox => ThreadAction::MoveToInbox,
        BulkOperation::MoveToSpam => ThreadAction::MoveToSpam,
        BulkOperation::DeleteForever => ThreadAction::DeleteForever,
    }
}
