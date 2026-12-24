//! Drafts as windows use them: saved, shown in every window, held while Undo is possible, and
//! deleted once sent.

use std::sync::Arc;
use std::time::Duration;

use kisa_contracts::{
    AccountId, CancelOutcome, Draft, DraftChange, DraftDiscard, DraftId, DraftInput, EventSink,
    KisaEvent, Reply, SendResult, ThreadId, ThreadKey, UndoSendSeconds, UserError, WindowId,
    fallback,
};
use kisa_db::{Db, StoreError};
use kisa_store::drafts::{self, StoredDraft, StoredDraftAttachment};

use crate::attachments::{Adoption, OutgoingAttachments, OwnedAttachments};
use crate::held_sends::{DraftKey, HeldSend, HeldSends};
use crate::off_thread;

const BEING_SENT: &str = "This message is being sent; undo it to make changes";

/// The windows drafts are shown in.
pub trait OpenWindows: Send + Sync {
    fn ids(&self) -> Vec<WindowId>;
}

pub struct Drafts {
    pub(crate) attachments: Arc<OutgoingAttachments>,
    pub(crate) db: Db,
    pub(crate) events: Arc<dyn EventSink>,
    pub(crate) owned: Arc<OwnedAttachments>,
    held: HeldSends,
    windows: Arc<dyn OpenWindows>,
}

impl Drafts {
    pub fn new(
        db: Db,
        attachments: Arc<OutgoingAttachments>,
        owned: Arc<OwnedAttachments>,
        windows: Arc<dyn OpenWindows>,
        events: Arc<dyn EventSink>,
    ) -> Self {
        Self {
            attachments,
            db,
            events,
            owned,
            held: HeldSends::default(),
            windows,
        }
    }

    pub async fn list_stashed(
        &self,
        owner: WindowId,
        account_ids: &[AccountId],
    ) -> Reply<Vec<Draft>> {
        let stashed = drafts::list_stashed_drafts(&self.db, account_ids)
            .await
            .map_err(|error| error.what)?;

        // A message waiting out its Undo send delay is not a stash yet.
        Ok(stashed
            .into_iter()
            .filter(|draft| !self.is_held(draft.account_id.as_ref(), &draft.id))
            .map(|draft| self.for_window(owner, draft))
            .collect())
    }

    /// The reply to go on with in a conversation, unless it is being sent.
    pub async fn load_for_thread(&self, owner: WindowId, key: &ThreadKey) -> Reply<Option<Draft>> {
        let draft = drafts::load_thread_draft(&self.db, key)
            .await
            .map_err(|error| error.what)?;

        Ok(draft
            .filter(|draft| !self.is_held(draft.account_id.as_ref(), &draft.id))
            .map(|draft| self.for_window(owner, draft)))
    }

    pub async fn save(&self, owner: WindowId, input: DraftInput) -> Reply<Draft> {
        if self.is_held(input.account_id.as_ref(), &input.id) {
            return Err(BEING_SENT.into());
        }

        let attached = self
            .attachments
            .records(owner, &input.attachments)
            .map_err(|error| error.into_user_error(fallback::SAVE_DRAFT))?;
        let saved = drafts::save_draft(&self.db, &input, attached.clone())
            .await
            .map_err(|error| error.what)?;
        self.delete_not_retained(saved.previous_attachments, attached.clone())
            .await;

        if let Some(replaced) = saved.replaced_draft_id {
            self.announce_removal(
                input.account_id.as_ref(),
                &replaced,
                input.thread_id.as_ref(),
            );
        }

        let draft = Draft {
            created_at: saved.created_at,
            updated_at: saved.updated_at,
            input,
        };
        self.announce_saved(owner, &draft, &attached);

        Ok(draft)
    }

    pub async fn discard(&self, request: &DraftDiscard) -> Reply<()> {
        if self.is_held(request.account_id.as_ref(), &request.draft_id) {
            return Err(BEING_SENT.into());
        }

        self.remove(request).await
    }

    async fn remove(&self, request: &DraftDiscard) -> Reply<()> {
        let removed = drafts::discard_draft(&self.db, request)
            .await
            .map_err(|error| error.what)?;

        if let Some(removed) = &removed {
            self.announce_removal(
                removed.account_id.as_ref(),
                &request.draft_id,
                removed.thread_id.as_ref(),
            );
        }

        if !request.preserve_attachments {
            let attached = removed.map(|removed| removed.attachments);
            self.delete_files_of(request.draft_id.clone(), attached.unwrap_or_default())
                .await;
        }

        Ok(())
    }

    /// Sends a message, waiting out the Undo send delay first if it comes from a saved draft.
    ///
    /// The draft outlives the wait: it is deleted only once the server has the message, so Undo or
    /// a failure leaves it as it was, and every window is shown it again. That is done here and not
    /// by the window, which may be gone by then.
    pub(crate) async fn send(
        &self,
        owner: WindowId,
        account_id: &AccountId,
        draft_id: Option<&DraftId>,
        undo: UndoSendSeconds,
        send: impl Future<Output = Result<Vec<String>, UserError>>,
    ) -> Reply<SendResult> {
        let Some(draft_id) = draft_id else {
            return match send.await {
                Ok(refused_recipients) => Ok(SendResult::Sent { refused_recipients }),
                Err(error) => Err(error),
            };
        };
        let delay = Duration::from_secs(undo.seconds().into());
        let key = DraftKey {
            account_id: account_id.clone(),
            draft_id: draft_id.clone(),
        };
        let remove = async {
            // A draft left behind invites sending it twice, but the message is out: this cannot
            // make the send fail.
            let request = DraftDiscard {
                account_id: Some(account_id.clone()),
                draft_id: draft_id.clone(),
                preserve_attachments: false,
            };

            if self.remove(&request).await.is_err() {
                tracing::warn!("message sent, but its draft was not removed");
            }
        };

        match self.held.hold(key, owner, delay, send, remove).await {
            Ok(HeldSend::Sent(refused_recipients)) => Ok(SendResult::Sent { refused_recipients }),
            Ok(HeldSend::Canceled) => {
                self.show_again(account_id, draft_id).await;

                Ok(SendResult::Canceled)
            }
            Err(error) => {
                self.show_again(account_id, draft_id).await;

                Err(UserError::new(error.to_string()))
            }
        }
    }

    /// Undo for a message waiting out its delay. One whose draft a newer reply has replaced is not
    /// taken back: it goes as it was, so nothing is lost.
    pub async fn cancel_send(
        &self,
        owner: WindowId,
        account_id: &AccountId,
        draft_id: &DraftId,
    ) -> Reply<CancelOutcome> {
        let draft = drafts::load_draft(&self.db, account_id, draft_id)
            .await
            .map_err(|error| error.what)?;

        if draft.is_none() {
            return Ok(CancelOutcome::TooLate);
        }

        let key = DraftKey {
            account_id: account_id.clone(),
            draft_id: draft_id.clone(),
        };

        self.held
            .cancel(&key, owner)
            .await
            .map_err(|error| UserError::new(error.to_string()))
    }

    /// Sends every held message now, for quitting.
    pub async fn release_held(&self) {
        self.held.release_all().await;
    }

    /// Deletes a disconnected account's drafts. The windows hear of the account instead.
    pub async fn forget_account(&self, account_id: &AccountId) -> Result<(), StoreError> {
        let attached = drafts::forget_account_drafts(&self.db, account_id).await?;
        let owned = Arc::clone(&self.owned);
        off_thread(move || owned.delete(&attached)).await;

        Ok(())
    }

    /// Copies the files of scheduled messages that Kisa has no copy of in this profile, as in a
    /// database from another one. At the start, before anything is sent or deleted. What cannot be
    /// copied stays as it is, and sending it asks the user.
    pub async fn copy_scheduled_files(&self) -> Result<(), StoreError> {
        for files in drafts::scheduled_files(&self.db).await? {
            let owned = Arc::clone(&self.owned);
            let (draft_id, attached) = (files.draft_id.clone(), files.attachments.clone());
            let Ok(Adoption {
                attachments,
                created,
            }) = off_thread(move || owned.adopt(&draft_id, attached)).await
            else {
                tracing::warn!("a scheduled message's files could not be copied");
                continue;
            };

            if created.is_empty() {
                continue;
            }

            if !matches!(
                drafts::replace_scheduled_files(&self.db, files, attachments).await,
                Ok(true)
            ) {
                let owned = Arc::clone(&self.owned);
                off_thread(move || owned.delete(&created)).await;
            }
        }

        Ok(())
    }

    /// Deletes copies of files that belong to no draft, as a crash can leave some. At the start,
    /// before anything is saved.
    pub async fn delete_orphaned_files(&self) -> Result<(), StoreError> {
        let attached = drafts::all_draft_attachments(&self.db).await?;
        let owned = Arc::clone(&self.owned);
        off_thread(move || owned.delete_orphans(&attached)).await;

        Ok(())
    }

    fn is_held(&self, account_id: Option<&AccountId>, draft_id: &DraftId) -> bool {
        account_id.is_some_and(|account_id| {
            self.held.is_held(&DraftKey {
                account_id: account_id.clone(),
                draft_id: draft_id.clone(),
            })
        })
    }

    /// Shows a draft in every window again, as its wait ended without the message going out.
    /// Nothing if it is gone, as when a newer reply replaced it.
    async fn show_again(&self, account_id: &AccountId, draft_id: &DraftId) {
        match drafts::load_draft(&self.db, account_id, draft_id).await {
            Ok(Some(draft)) => self.announce(&draft),
            Ok(None) => {}
            Err(_) => tracing::warn!("a draft that was not sent could not be shown again"),
        }
    }

    pub(crate) fn for_window(&self, owner: WindowId, draft: StoredDraft) -> Draft {
        let attachments =
            self.attachments
                .restore(owner, draft.attachments.clone(), &draft.body.html);

        draft.into_draft(attachments)
    }

    /// Shows a stored draft in every window, each with its own references to the files.
    pub(crate) fn announce(&self, draft: &StoredDraft) {
        for window in self.windows.ids() {
            self.events.send(KisaEvent::DraftChanged {
                to: window,
                change: DraftChange::Upsert(self.for_window(window, draft.clone())),
            });
        }
    }

    /// The window that saved the draft keeps the references it has.
    fn announce_saved(&self, owner: WindowId, draft: &Draft, attached: &[StoredDraftAttachment]) {
        for window in self.windows.ids() {
            let mut draft = draft.clone();

            if window != owner {
                let entries = attached.iter().cloned().map(Some).collect();
                draft.input.attachments =
                    self.attachments
                        .restore(window, entries, &draft.input.body.html);
            }

            self.events.send(KisaEvent::DraftChanged {
                to: window,
                change: DraftChange::Upsert(draft),
            });
        }
    }

    pub(crate) fn announce_removal(
        &self,
        account_id: Option<&AccountId>,
        draft_id: &DraftId,
        thread_id: Option<&ThreadId>,
    ) {
        for window in self.windows.ids() {
            self.events.send(KisaEvent::DraftChanged {
                to: window,
                change: DraftChange::Remove {
                    account_id: account_id.cloned(),
                    draft_id: draft_id.clone(),
                    thread_id: thread_id.cloned(),
                },
            });
        }
    }

    pub(crate) async fn delete_not_retained(
        &self,
        previous: Vec<StoredDraftAttachment>,
        retained: Vec<StoredDraftAttachment>,
    ) {
        if previous.is_empty() {
            return;
        }

        let owned = Arc::clone(&self.owned);
        off_thread(move || owned.delete_not_retained(&previous, &retained)).await;
    }

    /// Deletes Kisa's copies of what a draft that is gone attached.
    pub(crate) async fn delete_files_of(
        &self,
        draft_id: DraftId,
        attached: Vec<StoredDraftAttachment>,
    ) {
        let owned = Arc::clone(&self.owned);
        off_thread(move || {
            owned.delete(&attached);
            owned.delete_draft(&draft_id);
        })
        .await;
    }
}
