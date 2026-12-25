//! Drafts: new messages put aside, and the one unsent reply a conversation can have.

use kisa_contracts::{
    AccountId, Draft, DraftChange, DraftDiscard, DraftId, DraftInput, DraftKind, EpochMs,
    KisaEvent, Reply, SignatureSnapshot, ThreadKey, WindowId, fallback,
};
use kisa_text::whitespace::trim;

use super::FakeWorld;
use super::attachments::OutgoingFile;

/// A draft as it is stored: its files, not one window's references to them.
#[derive(Clone)]
pub(crate) struct StoredDraft {
    pub created_at: EpochMs,
    pub files: Vec<OutgoingFile>,
    /// Without attachments, which are in `files`.
    pub input: DraftInput,
    pub updated_at: EpochMs,
}

impl StoredDraft {
    pub fn is(&self, account_id: Option<&AccountId>, draft_id: &DraftId) -> bool {
        self.input.id == *draft_id && self.input.account_id.as_ref() == account_id
    }
}

/// Whether a chosen signature belongs to the draft's account and shows something.
pub(super) fn is_valid_signature(input: &DraftInput) -> bool {
    input.signature.as_ref().is_none_or(
        |SignatureSnapshot {
             account_id,
             html,
             text,
             ..
         }| {
            input.account_id.as_ref() == Some(account_id)
                && !input.signature_removed
                && !(trim(html).is_empty() && trim(text).is_empty())
        },
    )
}

fn is_valid_context(input: &DraftInput) -> bool {
    let matches_kind = if input.kind == DraftKind::New {
        input.message_id.is_none() && input.thread_id.is_none()
    } else {
        input.account_id.is_some() && input.message_id.is_some() && input.thread_id.is_some()
    };

    matches_kind && is_valid_signature(input)
}

impl FakeWorld {
    /// The draft as one window sees it.
    pub(super) fn draft_for(&mut self, owner: WindowId, draft: &StoredDraft) -> Draft {
        Draft {
            created_at: draft.created_at,
            input: DraftInput {
                attachments: self.refer_to(owner, &draft.files),
                ..draft.input.clone()
            },
            updated_at: draft.updated_at,
        }
    }

    pub fn stashed_drafts(&mut self, owner: WindowId, accounts: &[AccountId]) -> Reply<Vec<Draft>> {
        self.enter(owner, fallback::WINDOW_UNKNOWN)?;
        let mut stashed: Vec<_> = self
            .drafts
            .iter()
            .filter(|draft| {
                let account_id = draft.input.account_id.as_ref();

                draft.input.kind == DraftKind::New
                    && account_id.is_none_or(|account_id| accounts.contains(account_id))
                    && !self.is_scheduled(&draft.input.id)
                    && !self.is_held(account_id, &draft.input.id)
            })
            .cloned()
            .collect();
        stashed.sort_by_key(|draft| std::cmp::Reverse(draft.updated_at));

        Ok(stashed
            .iter()
            .map(|draft| self.draft_for(owner, draft))
            .collect())
    }

    pub fn thread_draft(&mut self, owner: WindowId, key: &ThreadKey) -> Reply<Option<Draft>> {
        self.enter(owner, fallback::WINDOW_UNKNOWN)?;
        let found = self
            .drafts
            .iter()
            .filter(|draft| {
                draft.input.account_id.as_ref() == Some(&key.account_id)
                    && draft.input.thread_id.as_ref() == Some(&key.thread_id)
            })
            .max_by_key(|draft| draft.updated_at)
            .filter(|draft| {
                !self.is_held(Some(&key.account_id), &draft.input.id)
                    && !self.is_scheduled(&draft.input.id)
            })
            .cloned();

        Ok(found.map(|draft| self.draft_for(owner, &draft)))
    }

    /// Saves a draft. A conversation has one, so another one for it is replaced.
    pub fn save_draft(&mut self, owner: WindowId, input: DraftInput) -> Reply<Draft> {
        self.enter(owner, fallback::WINDOW_UNKNOWN)?;
        self.require_not_held(input.account_id.as_ref(), &input.id)?;
        let files = self.files_of_draft(owner, &input.attachments)?;
        let is_connected = input
            .account_id
            .as_ref()
            .is_none_or(|account_id| self.has_account(account_id));

        if !is_valid_context(&input) || !is_connected || self.is_scheduled(&input.id) {
            return Err(fallback::SAVE_DRAFT.into());
        }

        let replaced = input.thread_id.as_ref().and_then(|thread_id| {
            self.drafts
                .iter()
                .find(|draft| {
                    draft.input.thread_id.as_ref() == Some(thread_id)
                        && draft.input.account_id == input.account_id
                        && draft.input.id != input.id
                })
                .map(|draft| draft.input.id.clone())
        });

        if let Some(draft_id) = replaced {
            self.remove_draft(input.account_id.as_ref(), &draft_id);
        }

        let draft = self.store_draft(input, files);
        self.announce_draft(&draft);

        Ok(self.draft_for(owner, &draft))
    }

    /// Writes a draft, keeping when an earlier one with its id was started.
    pub(super) fn store_draft(
        &mut self,
        input: DraftInput,
        files: Vec<OutgoingFile>,
    ) -> StoredDraft {
        let now = self.now();
        let existing = self
            .drafts
            .iter()
            .position(|draft| draft.input.id == input.id)
            .map(|index| self.drafts.remove(index));
        let draft = StoredDraft {
            created_at: existing.map_or(now, |existing| existing.created_at),
            files,
            input: DraftInput {
                attachments: Vec::new(),
                ..input
            },
            updated_at: now,
        };
        self.drafts.push(draft.clone());
        draft
    }

    pub fn discard_draft(&mut self, request: &DraftDiscard) -> Reply<()> {
        self.require_not_held(request.account_id.as_ref(), &request.draft_id)?;

        if self.is_scheduled(&request.draft_id) {
            return Err(fallback::DISCARD_DRAFT.into());
        }

        self.remove_draft(request.account_id.as_ref(), &request.draft_id);

        Ok(())
    }

    /// Deletes a draft and says so, if there is one.
    pub(super) fn remove_draft(&mut self, account_id: Option<&AccountId>, draft_id: &DraftId) {
        let Some(index) = self
            .drafts
            .iter()
            .position(|draft| draft.is(account_id, draft_id))
        else {
            return;
        };
        let removed = self.drafts.remove(index);
        self.announce_draft_removal(removed.input);
    }

    pub(super) fn announce_draft_removal(&mut self, input: DraftInput) {
        for window in self.windows.open.clone() {
            self.emit(KisaEvent::DraftChanged {
                to: window,
                change: DraftChange::Remove {
                    account_id: input.account_id.clone(),
                    draft_id: input.id.clone(),
                    thread_id: input.thread_id.clone(),
                },
            });
        }
    }

    /// Shows every open window the draft, each with its own references to the files.
    pub(super) fn announce_draft(&mut self, draft: &StoredDraft) {
        for window in self.windows.open.clone() {
            let change = DraftChange::Upsert(self.draft_for(window, draft));
            self.emit(KisaEvent::DraftChanged { to: window, change });
        }
    }

    pub(super) fn find_draft(
        &self,
        account_id: &AccountId,
        draft_id: &DraftId,
    ) -> Option<&StoredDraft> {
        self.drafts
            .iter()
            .find(|draft| draft.is(Some(account_id), draft_id))
    }

    fn require_not_held(&self, account_id: Option<&AccountId>, draft_id: &DraftId) -> Reply<()> {
        if self.is_held(account_id, draft_id) {
            return Err("This message is being sent; undo it to make changes".into());
        }

        Ok(())
    }
}
