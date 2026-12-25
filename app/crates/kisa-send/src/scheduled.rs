//! Everything that is sent, now or later: what the user asks for, and the worker that sends it when it
//! is due.

mod sends;
mod validation;
mod worker;

use std::sync::Arc;

use kisa_contracts::{
    AccountId, DraftInput, KisaEvent, Reply, ScheduleRequest, ScheduledAttention,
    ScheduledChangeKind, ScheduledEditAction, ScheduledEditResult, ScheduledEditSession,
    ScheduledKey, ScheduledPage, ScheduledPageRequest, ScheduledSummary, UserError, WindowId,
    fallback,
};
use kisa_db::{Clock, StoreError};
use kisa_store::drafts::StoredDraftAttachment;
use kisa_store::scheduled::{
    self as store, EditOutcome, EditedMessage, NewSchedule, Restart, ScheduledError,
};
use tokio::sync::{Notify, OnceCell};

use crate::attachments::Adoption;
use crate::drafts::Drafts;
use crate::off_thread;
use validation::to_deliverable;

use sends::Senders;
pub use worker::{
    DeliveryFailure, HandOver, NotSent, OutcomePresenter, ScheduledDelivery, SentLookup,
};

const NOT_IN_FUTURE: &str = "Choose a future time for this scheduled email";

pub struct ScheduledMail {
    clock: Clock,
    drafts: Arc<Drafts>,
    /// Set once what an earlier run left is taken over: see [`recover`](Self::recover).
    recovered: OnceCell<()>,
    senders: Senders,
    wake: Notify,
}

fn refused(error: ScheduledError) -> UserError {
    UserError::new(error.to_string())
}

impl ScheduledMail {
    /// `clock` is the database's.
    pub fn new(drafts: Arc<Drafts>, clock: Clock) -> Self {
        Self {
            clock,
            drafts,
            recovered: OnceCell::new(),
            senders: Senders::default(),
            wake: Notify::new(),
        }
    }

    pub async fn list_page(&self, request: &ScheduledPageRequest) -> Reply<ScheduledPage> {
        store::list_scheduled_page(&self.drafts.db, request)
            .await
            .map_err(refused)
    }

    pub async fn attention(&self, account_ids: &[AccountId]) -> Reply<ScheduledAttention> {
        store::read_attention(&self.drafts.db, account_ids)
            .await
            .map_err(|error| error.what.into())
    }

    pub async fn schedule(
        &self,
        owner: WindowId,
        request: ScheduleRequest,
    ) -> Reply<ScheduledSummary> {
        let key = request.key;

        if request.scheduled_at <= (self.clock)() {
            return Err(NOT_IN_FUTURE.into());
        }

        let draft = to_deliverable(&key, request.draft)?;
        let adoption = self
            .adopt(owner, &key, &draft, fallback::SCHEDULE_MAIL)
            .await?;
        let scheduled = store::schedule(
            &self.drafts.db,
            NewSchedule {
                key: key.clone(),
                draft,
                attachments: adoption.attachments.clone(),
                scheduled_at: request.scheduled_at,
            },
        )
        .await;
        let scheduled = match scheduled {
            Ok(scheduled) => scheduled,
            Err(error) => {
                self.undo(adoption).await;
                return Err(refused(error));
            }
        };

        self.drafts
            .delete_not_retained(scheduled.previous_attachments, adoption.attachments)
            .await;
        self.drafts
            .announce_removal(Some(&key.account_id), &key.draft_id, None);
        self.announce(&key, ScheduledChangeKind::Upsert);
        self.wake();

        Ok(scheduled.item)
    }

    pub async fn begin_edit(
        &self,
        owner: WindowId,
        key: &ScheduledKey,
    ) -> Reply<ScheduledEditSession> {
        let (draft, item) = store::load_scheduled(&self.drafts.db, key)
            .await
            .map_err(refused)?;

        Ok(ScheduledEditSession {
            draft: self.drafts.for_window(owner, draft),
            item,
        })
    }

    pub async fn finish_edit(
        &self,
        owner: WindowId,
        key: &ScheduledKey,
        action: ScheduledEditAction,
    ) -> Reply<ScheduledEditResult> {
        let now = (self.clock)();
        // Sending now leaves the editor nothing to go on with.
        let is_over = matches!(action, ScheduledEditAction::SendNow { .. });
        let (draft, restart) = match action {
            ScheduledEditAction::Discard => {
                self.discard(key).await?;

                return Ok(ScheduledEditResult::Finished);
            }
            ScheduledEditAction::Save { draft } => (draft, None),
            ScheduledEditAction::Reschedule {
                allow_possible_duplicate,
                draft,
                scheduled_at,
            } => {
                if scheduled_at <= now {
                    return Err(NOT_IN_FUTURE.into());
                }

                (
                    draft,
                    Some(Restart {
                        at: scheduled_at,
                        allow_possible_duplicate,
                    }),
                )
            }
            ScheduledEditAction::SendNow {
                allow_possible_duplicate,
                draft,
            } => (
                draft,
                Some(Restart {
                    at: now,
                    allow_possible_duplicate,
                }),
            ),
        };
        let draft = to_deliverable(key, draft)?;
        let adoption = self
            .adopt(owner, key, &draft, fallback::FINISH_SCHEDULED_MAIL_EDIT)
            .await?;
        let edited = EditedMessage {
            draft,
            attachments: adoption.attachments.clone(),
            restart,
        };

        let (draft, item, previous) = match store::finish_edit(&self.drafts.db, key, edited).await {
            Ok(EditOutcome::Saved {
                draft,
                item,
                previous_attachments,
            }) => (draft, item, previous_attachments),
            Ok(EditOutcome::PossibleDuplicate) => {
                self.undo(adoption).await;
                return Ok(ScheduledEditResult::PossibleDuplicate);
            }
            Err(error) => {
                self.undo(adoption).await;
                return Err(refused(error));
            }
        };

        self.drafts
            .delete_not_retained(previous, adoption.attachments)
            .await;
        self.announce(key, ScheduledChangeKind::Upsert);
        self.wake();

        Ok(if is_over {
            ScheduledEditResult::Finished
        } else {
            ScheduledEditResult::Saved(ScheduledEditSession {
                draft: self.drafts.for_window(owner, draft),
                item,
            })
        })
    }

    pub async fn cancel_to_stash(&self, key: &ScheduledKey) -> Reply<()> {
        let draft = store::cancel_to_stash(&self.drafts.db, key)
            .await
            .map_err(refused)?;
        self.drafts.announce(&draft);
        self.announce(key, ScheduledChangeKind::Remove);

        Ok(())
    }

    pub async fn discard(&self, key: &ScheduledKey) -> Reply<()> {
        let discarded = store::discard_scheduled(&self.drafts.db, key)
            .await
            .map_err(refused)?;
        self.announce(key, ScheduledChangeKind::Remove);
        self.drafts
            .delete_files_of(key.draft_id.clone(), discarded.attachments)
            .await;

        Ok(())
    }

    pub async fn send_now(&self, key: &ScheduledKey, allow_possible_duplicate: bool) -> Reply<()> {
        store::send_now(&self.drafts.db, key, allow_possible_duplicate)
            .await
            .map_err(refused)?;
        self.announce(key, ScheduledChangeKind::Upsert);
        self.wake();

        Ok(())
    }

    /// Takes a disconnected account's mail off the schedule, with what was on its way. Its drafts are deleted separately.
    pub async fn forget_account(&self, account_id: &AccountId) -> Result<(), StoreError> {
        let forgotten = store::forget_account_scheduled(&self.drafts.db, account_id).await?;

        for draft_id in forgotten {
            let key = ScheduledKey {
                account_id: account_id.clone(),
                draft_id,
            };
            self.announce(&key, ScheduledChangeKind::Remove);
        }

        self.senders.forget_account(account_id);

        Ok(())
    }

    /// Has the worker look again now: after the computer slept, once it is online, and when the
    /// main window can show outcomes.
    pub fn wake(&self) {
        self.wake.notify_one();
    }

    /// Gives up the claims of an earlier run and lists what it had on its way, once. Before anything
    /// of this run is stored as such, which would be taken for the earlier one's.
    async fn recover(&self) -> Result<(), StoreError> {
        self.recovered
            .get_or_try_init(|| store::delivery::release_all(&self.drafts.db))
            .await
            .map(drop)
    }

    fn announce(&self, key: &ScheduledKey, kind: ScheduledChangeKind) {
        self.drafts.events.send(KisaEvent::ScheduledMailChanged {
            key: key.clone(),
            kind,
        });
    }

    /// Kisa's own copies of the draft's files, so that it can be sent whatever becomes of them.
    async fn adopt(
        &self,
        owner: WindowId,
        key: &ScheduledKey,
        draft: &DraftInput,
        otherwise: &'static str,
    ) -> Reply<Adoption> {
        let records: Vec<StoredDraftAttachment> = self
            .drafts
            .attachments
            .records(owner, &draft.attachments)
            .map_err(|error| error.into_user_error(otherwise))?;

        if records.is_empty() {
            return Ok(Adoption {
                attachments: Vec::new(),
                created: Vec::new(),
            });
        }

        let (owned, draft_id) = (Arc::clone(&self.drafts.owned), key.draft_id.clone());

        off_thread(move || owned.adopt(&draft_id, records))
            .await
            .map_err(|error| error.into_user_error(otherwise))
    }

    /// Deletes copies made for a change that was not stored.
    async fn undo(&self, adoption: Adoption) {
        let owned = Arc::clone(&self.drafts.owned);
        off_thread(move || owned.delete(&adoption.created)).await;
    }
}
