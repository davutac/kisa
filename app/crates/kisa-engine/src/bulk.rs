//! One action over a selection, which may span accounts.

use std::collections::{HashMap, HashSet};

use kisa_contracts::{BulkOperation, BulkRequest, BulkResult, ThreadId, ThreadKey};
use kisa_mail::ids::AccountId;
use kisa_mail::mutations::{ReportableThreads, ThreadAction, partition_reportable_threads};

use crate::Engine;
use crate::changes::Ending;
use crate::error::EngineError;

/// Conversations changed together; when they fail the other rounds stand. No more than one event
/// brings up to date, so every conversation of a round reaches the UI changed.
const ROUND_SIZE: usize = 200;

impl Engine {
    /// Changes each account's conversations in rounds, and answers which did not change so the UI
    /// can put them back. Every round is saved before any is carried out, so quitting leaves none
    /// out. As with the [actions on one](Self::trash_thread), the call sets the order.
    pub fn bulk_mutate_threads(
        &self,
        request: BulkRequest,
    ) -> impl Future<Output = Result<BulkResult, EngineError>> + Send + use<> {
        let place = self.take_place();
        let engine = self.clone();

        async move {
            request.validate().map_err(|_| EngineError::SelectionSize)?;

            let (under_way, mut result) = {
                let _place = place.await;

                engine.save_rounds(request).await
            };

            for (round, ending) in under_way {
                match ending.wait().await {
                    Ok(()) => result.succeeded.extend(round),
                    Err(_) => result.failed.extend(round),
                }
            }

            Ok(result)
        }
    }

    /// The rounds that are saved, and what could not be.
    async fn save_rounds(
        &self,
        request: BulkRequest,
    ) -> (Vec<(Vec<ThreadKey>, Ending)>, BulkResult) {
        let action = to_thread_action(request.operation);
        let mut result = BulkResult::default();
        let mut under_way = Vec::new();

        for (account_id, thread_ids) in by_account(request.threads) {
            let to_keys = |thread_ids: &[ThreadId]| -> Vec<ThreadKey> {
                thread_ids
                    .iter()
                    .map(|thread_id| ThreadKey {
                        account_id: account_id.clone(),
                        thread_id: thread_id.clone(),
                    })
                    .collect()
            };
            let split = match action {
                // Report spam refuses a conversation of only the user's own mail. Set apart, it
                // fails alone rather than passing as reported because others in the round had mail
                // to move.
                ThreadAction::MoveToSpam => self.split(&account_id, &thread_ids).await,
                _ => Ok(ReportableThreads {
                    own_only: Vec::new(),
                    reportable: thread_ids.clone(),
                }),
            };
            let Ok(split) = split else {
                result.failed.extend(to_keys(&thread_ids));
                continue;
            };
            result.failed.extend(to_keys(&split.own_only));

            if split.reportable.is_empty() {
                continue;
            }

            let rounds: Vec<Vec<ThreadId>> = split
                .reportable
                .chunks(ROUND_SIZE)
                .map(<[_]>::to_vec)
                .collect();

            match self
                .save_asked(&account_id, rounds.clone(), action.clone(), request.is_undo)
                .await
            {
                Ok(endings) => {
                    under_way.extend(rounds.iter().map(|round| to_keys(round)).zip(endings))
                }
                Err(_) => result.failed.extend(to_keys(&split.reportable)),
            }
        }

        (under_way, result)
    }

    /// Read from the cache alone, so no server is asked about conversations with nothing to report.
    async fn split(
        &self,
        account_id: &AccountId,
        thread_ids: &[ThreadId],
    ) -> Result<ReportableThreads, EngineError> {
        let (id, thread_ids) = (account_id.clone(), thread_ids.to_vec());

        self.run_account_work(account_id, |engine| async move {
            Ok(partition_reportable_threads(engine.store(), &id, &thread_ids).await?)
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
