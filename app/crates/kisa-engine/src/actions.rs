//! Changes the user makes. Those to conversations are saved first, and those to labels are made while
//! the user waits. Either goes to the server, then to the cache and the lists.

use kisa_contracts::ThreadKey;
use kisa_db::Db;
use kisa_mail::MailError;
use kisa_mail::ids::{AccountId, LabelId, ThreadId};
use kisa_mail::labels::{LabelResult, create_label, delete_label, rename_label};
use kisa_mail::mutations::{Applied, SavedAction, ThreadAction, apply_saved_action};
use kisa_mail::store::MailAccount;
use kisa_mail::sync::SyncScope;
use kisa_store::mail_changes::{MailChange, NewChange, begin_change};
use kisa_store::sql::to_mail_error;

use crate::Engine;
use crate::arrivals::TextSource;
use crate::changes::{Asker, Ending};
use crate::error::EngineError;
use crate::worker::SyncSource;

/// How a change to mail ends. It does not borrow the engine, so that it can be made where the user asks
/// and awaited elsewhere.
pub trait Acting: Future<Output = Result<(), EngineError>> + Send + 'static {}

impl<T: Future<Output = Result<(), EngineError>> + Send + 'static> Acting for T {}

/// One change to an account's mail on its server.
pub(crate) enum Change {
    Threads(MailChange),
    CreateLabel { name: String },
    RenameLabel { label_id: LabelId, name: String },
    DeleteLabel { label_id: LabelId },
}

impl Change {
    /// What changed in the cache, and the label a change to labels leaves.
    async fn apply(
        &self,
        scope: &mut SyncScope<'_>,
        db: &Db,
    ) -> Result<(Applied, Option<LabelResult>), MailError> {
        let (changes, label) = match self {
            Self::Threads(change) => {
                let saved = SavedAction {
                    action: &change.action,
                    found: &change.found,
                    known: &change.copies,
                    message_ids: &change.message_ids,
                    was_begun: change.attempts > 0,
                };
                let applied = apply_saved_action(scope, saved, |copies, found| async move {
                    begin_change(db, change.id, copies, found)
                        .await
                        .map_err(to_mail_error)
                });

                return Ok((applied.await?, None));
            }
            Self::CreateLabel { name } => {
                let created = create_label(scope, name).await?;

                (created.changes, Some(created.label))
            }
            Self::RenameLabel { label_id, name } => {
                let renamed = rename_label(scope, label_id, name).await?;

                (renamed.changes, Some(renamed.label))
            }
            Self::DeleteLabel { label_id } => (delete_label(scope, label_id).await?, None),
        };

        Ok((Applied::Done(changes), label))
    }

    fn acted_on(&self) -> &[ThreadId] {
        match self {
            Self::Threads(change) => &change.thread_ids,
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

/// Each of these is saved whether or not there is a connection, and answers once the server has it: see
/// [`changes`](crate::changes). An error means that it was not made and will not be, unless the
/// account's work was stopped.
///
/// They count as made in the order they are called, not awaited. What each returns must still be
/// awaited, or nothing is saved.
impl Engine {
    /// `read` is the state to move to.
    pub fn set_thread_read(&self, key: &ThreadKey, read: bool) -> impl Acting + use<> {
        self.act_on_thread(key, ThreadAction::SetRead { read })
    }

    pub fn set_thread_label(
        &self,
        key: &ThreadKey,
        label_id: LabelId,
        applied: bool,
    ) -> impl Acting + use<> {
        self.act_on_thread(key, ThreadAction::SetLabel { label_id, applied })
    }

    pub fn trash_thread(&self, key: &ThreadKey) -> impl Acting + use<> {
        self.act_on_thread(key, ThreadAction::Trash)
    }

    pub fn delete_thread_forever(&self, key: &ThreadKey) -> impl Acting + use<> {
        self.act_on_thread(key, ThreadAction::DeleteForever)
    }

    /// Out of Spam or Trash and back into the Inbox.
    pub fn mark_thread_not_spam(&self, key: &ThreadKey) -> impl Acting + use<> {
        self.act_on_thread(key, ThreadAction::MoveToInbox)
    }

    /// Every copy but the user's own sent mail and drafts.
    pub fn report_thread_spam(&self, key: &ThreadKey) -> impl Acting + use<> {
        self.act_on_thread(key, ThreadAction::MoveToSpam)
    }

    fn act_on_thread(&self, key: &ThreadKey, action: ThreadAction) -> impl Acting + use<> {
        let place = self.take_place();
        let (engine, key) = (self.clone(), key.clone());

        async move {
            let endings = {
                let _place = place.await;
                let groups = vec![vec![key.thread_id]];
                engine
                    .save_asked(&key.account_id, groups, action, false)
                    .await?
            };

            for ending in endings {
                ending.wait().await?;
            }

            Ok(())
        }
    }

    /// Saves changes the user waits for. Only while holding a [place](Self::take_place) in line.
    pub(crate) async fn save_asked(
        &self,
        account_id: &AccountId,
        groups: Vec<Vec<ThreadId>>,
        action: ThreadAction,
        is_undo: bool,
    ) -> Result<Vec<Ending>, EngineError> {
        let id = account_id.clone();
        let change = NewChange {
            action,
            is_quiet: false,
            is_undo,
        };

        self.run_account_work(account_id, |engine| async move {
            engine.require_account(&id).await?;
            engine.save_changes(&id, groups, change, Asker::Waits).await
        })
        .await
    }

    /// Puts a label on for a reader other than the user, which need not know when the server has it.
    pub async fn save_thread_label(
        &self,
        key: &ThreadKey,
        label_id: LabelId,
        applied: bool,
    ) -> Result<(), EngineError> {
        let change = NewChange {
            action: ThreadAction::SetLabel { label_id, applied },
            is_quiet: false,
            is_undo: false,
        };
        let key = key.clone();

        self.run_account_work(&key.account_id.clone(), |engine| async move {
            engine.save_unasked(&key, change).await
        })
        .await
    }

    /// Saves a change that nobody waits for.
    pub(crate) async fn save_unasked(
        &self,
        key: &ThreadKey,
        change: NewChange,
    ) -> Result<(), EngineError> {
        let groups = vec![vec![key.thread_id.clone()]];
        self.save_changes(&key.account_id, groups, change, Asker::None)
            .await?;

        Ok(())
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

            change.apply(&mut session.scope(), self.db()).await
        };
        let (applied, label) = session.finish(applied).await?;
        let (changes, is_found) = match applied {
            Applied::Done(changes) | Applied::TakenBack(changes) => (changes, true),
            Applied::NotFoundYet(changes) => (changes, false),
        };

        // Done on the server and in the cache. A list that could not be told is caught up by a
        // sync, which is no reason to call the change failed.
        let is_told = self
            .publish_changes(account_id, &changes, change.acted_on())
            .await
            .is_ok();
        ending.is_done = is_told && is_found;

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

        if is_found {
            Ok(label)
        } else {
            Err(EngineError::NotFoundYet)
        }
    }
}
