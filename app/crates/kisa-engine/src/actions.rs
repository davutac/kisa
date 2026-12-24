//! Changes the user makes: to the server first, then to the cache and the lists.

use kisa_contracts::ThreadKey;
use kisa_mail::MailError;
use kisa_mail::ids::{AccountId, LabelId, ThreadId};
use kisa_mail::labels::{LabelResult, create_label, delete_label, rename_label};
use kisa_mail::mutations::{ThreadAction, apply_thread_action};
use kisa_mail::store::{MailAccount, ThreadChanges};
use kisa_mail::sync::SyncScope;

use crate::Engine;
use crate::arrivals::TextSource;
use crate::error::EngineError;
use crate::worker::SyncSource;

/// One change to an account's mail on its server.
pub(crate) enum Change {
    Threads {
        thread_ids: Vec<ThreadId>,
        action: ThreadAction,
    },
    CreateLabel {
        name: String,
    },
    RenameLabel {
        label_id: LabelId,
        name: String,
    },
    DeleteLabel {
        label_id: LabelId,
    },
}

impl Change {
    /// What changed in the cache, and the label a change to labels leaves.
    async fn apply(
        &self,
        scope: &mut SyncScope<'_>,
    ) -> Result<(ThreadChanges, Option<LabelResult>), MailError> {
        match self {
            Self::Threads { thread_ids, action } => {
                let changes = apply_thread_action(scope, thread_ids, action.clone()).await?;

                Ok((changes, None))
            }
            Self::CreateLabel { name } => {
                let created = create_label(scope, name).await?;

                Ok((created.changes, Some(created.label)))
            }
            Self::RenameLabel { label_id, name } => {
                let renamed = rename_label(scope, label_id, name).await?;

                Ok((renamed.changes, Some(renamed.label)))
            }
            Self::DeleteLabel { label_id } => Ok((delete_label(scope, label_id).await?, None)),
        }
    }

    fn acted_on(&self) -> &[ThreadId] {
        match self {
            Self::Threads { thread_ids, .. } => thread_ids,
            _ => &[],
        }
    }
}

/// Asks for a sync when a change does not end well, whether it fails or panics: it may have reached
/// the server partway, and a sync brings the cache back in line.
struct SyncUnlessDone<'a> {
    account_id: &'a AccountId,
    engine: &'a Engine,
    is_done: bool,
}

impl Drop for SyncUnlessDone<'_> {
    fn drop(&mut self) {
        if !self.is_done {
            self.engine
                .request_sync(Some(self.account_id), SyncSource::Automatic);
        }
    }
}

impl Engine {
    /// `read` is the state to move to.
    pub async fn set_thread_read(&self, key: &ThreadKey, read: bool) -> Result<(), EngineError> {
        self.act_on_thread(key, ThreadAction::SetRead { read })
            .await
    }

    pub async fn set_thread_label(
        &self,
        key: &ThreadKey,
        label_id: LabelId,
        applied: bool,
    ) -> Result<(), EngineError> {
        self.act_on_thread(key, ThreadAction::SetLabel { label_id, applied })
            .await
    }

    pub async fn trash_thread(&self, key: &ThreadKey) -> Result<(), EngineError> {
        self.act_on_thread(key, ThreadAction::Trash).await
    }

    pub async fn delete_thread_forever(&self, key: &ThreadKey) -> Result<(), EngineError> {
        self.act_on_thread(key, ThreadAction::DeleteForever).await
    }

    /// Out of Spam or Trash and back into the Inbox.
    pub async fn mark_thread_not_spam(&self, key: &ThreadKey) -> Result<(), EngineError> {
        self.act_on_thread(key, ThreadAction::MoveToInbox).await
    }

    /// Every copy but the user's own sent mail and drafts.
    pub async fn report_thread_spam(&self, key: &ThreadKey) -> Result<(), EngineError> {
        self.act_on_thread(key, ThreadAction::MoveToSpam).await
    }

    async fn act_on_thread(
        &self,
        key: &ThreadKey,
        action: ThreadAction,
    ) -> Result<(), EngineError> {
        self.act_on_threads(&key.account_id, vec![key.thread_id.clone()], action)
            .await
    }

    /// One action on conversations of one account.
    pub(crate) async fn act_on_threads(
        &self,
        account_id: &AccountId,
        thread_ids: Vec<ThreadId>,
        action: ThreadAction,
    ) -> Result<(), EngineError> {
        let id = account_id.clone();

        self.run_account_work(account_id, |engine| async move {
            let account = engine.require_account(&id).await?;
            engine
                .change(&account, Change::Threads { thread_ids, action })
                .await?;

            Ok(())
        })
        .await
    }

    /// Carries out a change on the foreground connection, and shows what came of it.
    pub(crate) async fn change(
        &self,
        account: &MailAccount,
        change: Change,
    ) -> Result<Option<LabelResult>, EngineError> {
        let account_id = &account.account_id;
        let mut ending = SyncUnlessDone {
            account_id,
            engine: self,
            is_done: false,
        };
        let mut session = self.foreground_session(account).await?;
        let applied = {
            let _turn = self.cache_turn(account_id).await;

            change.apply(&mut session.scope()).await
        };
        let (changes, label) = session.finish(applied).await?;

        // Done on the server and in the cache. A list that could not be told is caught up by a
        // sync, which is no reason to call the change failed.
        ending.is_done = self
            .publish_changes(account_id, &changes, change.acted_on())
            .await
            .is_ok();

        if !changes.arrived.is_empty() {
            // Reading what the change touched can find new mail first. Its text is fetched apart,
            // so the user's change does not wait for it.
            let account = account.clone();
            self.start_account_work(account_id, |engine| async move {
                let _ = engine
                    .announce_arrivals(
                        &account.account_id,
                        &changes.arrived,
                        TextSource::Foreground(&account),
                    )
                    .await;
            });
        }

        Ok(label)
    }
}
