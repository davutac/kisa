//! Mail to send at a chosen time, and what became of it.
//!
//! The message of a scheduled row is a draft that the stash does not show. Every way out takes the
//! row away first or checks that it is still there, so a message leaves at most once.

use std::num::NonZeroU32;
use std::time::Duration;

use kisa_contracts::{
    AccountId, AttentionReason, DeliveryState, DraftId, DraftInput, DraftKind, EpochMs, KisaEvent,
    MAX_SCHEDULED_PREVIEW_LENGTH, MAX_SUBJECT_LENGTH, OutcomeIntent, OutcomeKind, Reply,
    SCHEDULED_PAGE_SIZE, ScheduleRequest, ScheduledAttachment, ScheduledAttention,
    ScheduledChangeKind, ScheduledEditAction, ScheduledEditResult, ScheduledEditSession,
    ScheduledKey, ScheduledPage, ScheduledPageRequest, ScheduledSummary, UserError, WindowId,
    fallback,
};
use kisa_shared::subject::truncate_subject;
use kisa_text::address::parse_mailbox;
use kisa_text::utf16;
use kisa_text::whitespace::{collapse, trim};

use super::FakeWorld;
use super::drafts::{StoredDraft, is_valid_signature};

const GONE: &str = "The scheduled email no longer exists";
const PAST: &str = "Choose a future time for this scheduled email";
const NOT_CONNECTED: &str = "The account is no longer connected";

#[derive(Clone)]
struct Row {
    attention: Option<AttentionReason>,
    key: ScheduledKey,
    revision: NonZeroU32,
    scheduled_at: EpochMs,
}

impl Row {
    fn is_possible_duplicate(&self) -> bool {
        self.attention == Some(AttentionReason::OutcomeUnknown)
    }

    fn state(&self) -> DeliveryState {
        if self.attention.is_some() {
            DeliveryState::Attention
        } else {
            DeliveryState::Scheduled
        }
    }

    /// What needs attention first, then by time.
    fn order(&self) -> (bool, EpochMs, &DraftId) {
        (
            self.attention.is_none(),
            self.scheduled_at,
            &self.key.draft_id,
        )
    }

    fn summary(&self, draft: &StoredDraft) -> ScheduledSummary {
        let input = &draft.input;

        ScheduledSummary {
            attachments: draft
                .files
                .iter()
                .map(|file| ScheduledAttachment {
                    filename: file.filename.clone(),
                    media_type: file.media_type.clone(),
                })
                .collect(),
            attention_reason: self.attention,
            delivery_state: self.state(),
            is_reply: input.kind != DraftKind::New,
            key: self.key.clone(),
            next_attempt_at: self.attention.is_none().then_some(self.scheduled_at),
            preview: utf16::prefix(&collapse(&input.body.text), MAX_SCHEDULED_PREVIEW_LENGTH)
                .to_owned(),
            recipients: [&input.to, &input.cc, &input.bcc]
                .into_iter()
                .flatten()
                .cloned()
                .collect(),
            revision: self.revision,
            scheduled_at: self.scheduled_at,
            subject: truncate_subject(input.subject.as_str().into()).into_owned(),
        }
    }
}

/// How long mail that is due waits for a connection before it tries again.
const RETRY: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(crate) struct Schedule {
    /// What the next messages that come due run into, in order.
    failures: Vec<AttentionReason>,
    /// Outcomes nobody has been shown yet.
    outcomes: Vec<(ScheduledKey, OutcomeKind)>,
    /// The window that shows outcomes, while it does.
    ready: Option<WindowId>,
    rows: Vec<Row>,
}

/// Whether the draft is the new message that `key` names, from its own account.
fn is_draft_of(key: &ScheduledKey, draft: &DraftInput) -> bool {
    draft.id == key.draft_id
        && draft.account_id.as_ref() == Some(&key.account_id)
        && draft.kind == DraftKind::New
        && draft.thread_id.is_none()
        && draft.message_id.is_none()
        && is_valid_signature(draft)
}

/// A draft with everything a message needs to leave without the user.
fn require_complete(key: &ScheduledKey, mut draft: DraftInput) -> Reply<DraftInput> {
    if !is_draft_of(key, &draft) {
        return Err("The scheduled draft does not match its account".into());
    }

    let recipients: Vec<_> = [&draft.to, &draft.cc, &draft.bcc]
        .into_iter()
        .flatten()
        .collect();

    if recipients.is_empty() {
        return Err("Add at least one recipient before scheduling".into());
    }

    if let Some(invalid) = recipients
        .iter()
        .find(|recipient| parse_mailbox(recipient).is_none())
    {
        return Err(UserError::new(format!(
            "Invalid recipient address: {invalid}"
        )));
    }

    let subject = trim(&draft.subject).to_owned();

    if subject.is_empty() {
        return Err("Add a subject before scheduling".into());
    }

    if utf16::is_longer_than(&subject, MAX_SUBJECT_LENGTH) {
        return Err("The subject is too long".into());
    }

    if trim(&draft.body.text).is_empty() {
        return Err("Add a message before scheduling".into());
    }

    draft.subject = subject;
    Ok(draft)
}

impl FakeWorld {
    fn row(&self, key: &ScheduledKey) -> Option<usize> {
        self.scheduled.rows.iter().position(|row| row.key == *key)
    }

    fn require_row(&self, key: &ScheduledKey) -> Reply<usize> {
        self.row(key).ok_or_else(|| GONE.into())
    }

    pub(super) fn is_scheduled(&self, draft_id: &DraftId) -> bool {
        self.scheduled
            .rows
            .iter()
            .any(|row| row.key.draft_id == *draft_id)
    }

    fn summary_of(&self, row: &Row) -> Option<ScheduledSummary> {
        self.find_draft(&row.key.account_id, &row.key.draft_id)
            .map(|draft| row.summary(draft))
    }

    fn scheduled_mail_changed(&mut self, key: &ScheduledKey, kind: ScheduledChangeKind) {
        self.emit(KisaEvent::ScheduledMailChanged {
            key: key.clone(),
            kind,
        });
    }

    // ------------------------------------------------------------ Lists

    /// The cursor is the number of rows already shown.
    pub fn scheduled_page(&self, request: &ScheduledPageRequest) -> Reply<ScheduledPage> {
        if request.account_ids.is_empty() {
            return Ok(ScheduledPage::default());
        }

        let start: usize = match &request.cursor {
            None => 0,
            Some(cursor) => cursor
                .parse()
                .map_err(|_| "The scheduled email page cursor is invalid")?,
        };
        let mut rows: Vec<_> = self
            .scheduled
            .rows
            .iter()
            .filter(|row| request.account_ids.contains(&row.key.account_id))
            .collect();
        rows.sort_by(|left, right| left.order().cmp(&right.order()));
        let end = start.saturating_add(SCHEDULED_PAGE_SIZE);

        Ok(ScheduledPage {
            items: rows
                .iter()
                .skip(start)
                .take(SCHEDULED_PAGE_SIZE)
                .filter_map(|row| self.summary_of(row))
                .collect(),
            next_cursor: (rows.len() > end).then(|| end.to_string()),
        })
    }

    pub fn scheduled_attention(&self, accounts: &[AccountId]) -> ScheduledAttention {
        let rows = || {
            self.scheduled
                .rows
                .iter()
                .filter(|row| accounts.contains(&row.key.account_id))
        };
        let count = rows().filter(|row| row.attention.is_some()).count();

        ScheduledAttention {
            count: u32::try_from(count).unwrap_or(u32::MAX),
            has_scheduled_mail: rows().next().is_some(),
        }
    }

    // ------------------------------------------------------------ Scheduling and editing

    pub fn schedule(
        &mut self,
        owner: WindowId,
        request: ScheduleRequest,
    ) -> Reply<ScheduledSummary> {
        self.enter(owner, fallback::WINDOW_UNKNOWN)?;
        let ScheduleRequest {
            key,
            draft,
            scheduled_at,
        } = request;

        if scheduled_at <= self.now() {
            return Err(PAST.into());
        }

        let draft = require_complete(&key, draft)?;
        let files = self.files_of_draft(owner, &draft.attachments)?;

        if !self.has_account(&key.account_id) {
            return Err(NOT_CONNECTED.into());
        }

        if self.is_scheduled(&key.draft_id) {
            return Err("This email is already scheduled".into());
        }

        if self.drafts.iter().any(|draft| {
            draft.input.id == key.draft_id
                && draft.input.account_id.as_ref() != Some(&key.account_id)
        }) {
            return Err("This draft belongs to another account".into());
        }

        let draft = self.store_draft(draft, files);
        let row = Row {
            attention: None,
            key: key.clone(),
            revision: NonZeroU32::MIN,
            scheduled_at,
        };
        let summary = row.summary(&draft);
        self.scheduled.rows.push(row);
        self.announce_draft_removal(draft.input);
        self.scheduled_mail_changed(&key, ScheduledChangeKind::Upsert);
        self.wait_until_due(&key, scheduled_at);

        Ok(summary)
    }

    /// Opening a message to edit it does not hold it back: it still leaves on time, and finishing
    /// the edit then finds it gone.
    pub fn begin_scheduled_edit(
        &mut self,
        owner: WindowId,
        key: &ScheduledKey,
    ) -> Reply<ScheduledEditSession> {
        self.enter(owner, fallback::WINDOW_UNKNOWN)?;
        let row = self.scheduled.rows[self.require_row(key)?].clone();
        let draft = self
            .find_draft(&key.account_id, &key.draft_id)
            .cloned()
            .ok_or(GONE)?;

        if draft.input.kind != DraftKind::New {
            return Err("Cancel this reply to change it. It goes back to its conversation.".into());
        }

        Ok(ScheduledEditSession {
            draft: self.draft_for(owner, &draft),
            item: row.summary(&draft),
        })
    }

    pub fn finish_scheduled_edit(
        &mut self,
        owner: WindowId,
        key: &ScheduledKey,
        action: ScheduledEditAction,
    ) -> Reply<ScheduledEditResult> {
        self.enter(owner, fallback::WINDOW_UNKNOWN)?;
        let now = self.now();
        let sends_now = matches!(action, ScheduledEditAction::SendNow { .. });
        // Without a new time the row keeps the one it has.
        let (draft, new_time, allow_possible_duplicate) = match action {
            ScheduledEditAction::Discard => {
                self.discard_scheduled(key)?;
                return Ok(ScheduledEditResult::Finished);
            }
            ScheduledEditAction::Save { draft } => (draft, None, true),
            ScheduledEditAction::Reschedule {
                allow_possible_duplicate,
                draft,
                scheduled_at,
            } => (draft, Some(scheduled_at), allow_possible_duplicate),
            ScheduledEditAction::SendNow {
                allow_possible_duplicate,
                draft,
            } => (draft, Some(now), allow_possible_duplicate),
        };
        if !is_draft_of(key, &draft) {
            return Err("The edited draft does not match its scheduled email".into());
        }

        let draft = require_complete(key, draft)?;

        if !sends_now && new_time.is_some_and(|at| at <= now) {
            return Err(PAST.into());
        }

        let files = self.files_of_draft(owner, &draft.attachments)?;
        let index = self.require_row(key)?;

        if !self.has_account(&key.account_id) {
            return Err(NOT_CONNECTED.into());
        }

        if self.scheduled.rows[index].is_possible_duplicate() && !allow_possible_duplicate {
            return Ok(ScheduledEditResult::PossibleDuplicate);
        }

        self.store_draft(draft, files);

        if let Some(at) = new_time {
            self.restart(index, at);
        } else {
            self.bump_revision(index);
        }

        self.scheduled_mail_changed(key, ScheduledChangeKind::Upsert);

        if sends_now {
            self.send_due(key, now);
            return Ok(ScheduledEditResult::Finished);
        }

        self.begin_scheduled_edit(owner, key)
            .map(ScheduledEditResult::Saved)
    }

    fn bump_revision(&mut self, index: usize) {
        let row = &mut self.scheduled.rows[index];
        row.revision = row.revision.saturating_add(1);
    }

    /// Gives a row a new time and forgets what went wrong before.
    fn restart(&mut self, index: usize, scheduled_at: EpochMs) {
        self.bump_revision(index);
        let row = &mut self.scheduled.rows[index];
        row.attention = None;
        row.scheduled_at = scheduled_at;
        let key = row.key.clone();
        self.wait_until_due(&key, scheduled_at);
    }

    pub fn cancel_scheduled_to_stash(&mut self, key: &ScheduledKey) -> Reply<()> {
        let index = self.require_row(key)?;
        self.scheduled.rows.remove(index);
        let now = self.now();
        let draft = self
            .drafts
            .iter_mut()
            .find(|draft| draft.is(Some(&key.account_id), &key.draft_id))
            .map(|draft| {
                draft.updated_at = now;
                draft.clone()
            });

        if let Some(draft) = draft {
            self.announce_draft(&draft);
        }

        self.scheduled_mail_changed(key, ScheduledChangeKind::Remove);

        Ok(())
    }

    pub fn discard_scheduled(&mut self, key: &ScheduledKey) -> Reply<()> {
        let index = self.require_row(key)?;
        self.forget_row(index);

        Ok(())
    }

    /// Deletes a row with its draft, which no window's stash shows.
    fn forget_row(&mut self, index: usize) {
        let row = self.scheduled.rows.remove(index);
        let key = row.key;
        self.drafts
            .retain(|draft| !draft.is(Some(&key.account_id), &key.draft_id));
        self.scheduled_mail_changed(&key, ScheduledChangeKind::Remove);
    }

    pub(super) fn forget_scheduled_of(&mut self, account_id: &AccountId) {
        while let Some(index) = self
            .scheduled
            .rows
            .iter()
            .position(|row| row.key.account_id == *account_id)
        {
            self.forget_row(index);
        }

        self.scheduled
            .outcomes
            .retain(|(key, _)| key.account_id != *account_id);
    }

    pub fn send_scheduled_now(
        &mut self,
        key: &ScheduledKey,
        allow_possible_duplicate: bool,
    ) -> Reply<()> {
        let index = self.require_row(key)?;

        if !self.has_account(&key.account_id) {
            return Err(NOT_CONNECTED.into());
        }

        if self.scheduled.rows[index].is_possible_duplicate() && !allow_possible_duplicate {
            return Err(
                "The mail server may already have sent this email. Confirm the possible \
                 duplicate before sending it again."
                    .into(),
            );
        }

        let now = self.now();
        self.restart(index, now);
        self.scheduled_mail_changed(key, ScheduledChangeKind::Upsert);
        self.send_due(key, now);

        Ok(())
    }

    // ------------------------------------------------------------ Coming due

    pub fn fail_next_delivery(&mut self, reason: AttentionReason) {
        self.scheduled.failures.push(reason);
    }

    fn wait_until_due(&mut self, key: &ScheduledKey, at: EpochMs) {
        let key = key.clone();
        self.at(at, move |world| world.send_due(&key, at));
    }

    /// Sends a row whose time came. A row that is gone, moved to another time or waiting for the
    /// user is left alone, so a timer that is no longer meant for it does nothing.
    fn send_due(&mut self, key: &ScheduledKey, at: EpochMs) {
        let Some(index) = self.row(key) else {
            return;
        };
        let row = &self.scheduled.rows[index];

        if row.scheduled_at != at || row.attention.is_some() {
            return;
        }

        if self.is_offline {
            let key = key.clone();
            return self.later(RETRY, move |world| world.send_due(&key, at));
        }

        let Some(draft) = self.find_draft(&key.account_id, &key.draft_id).cloned() else {
            return;
        };
        self.scheduled_mail_changed(key, ScheduledChangeKind::Upsert);
        let failure = (!self.scheduled.failures.is_empty())
            .then(|| self.scheduled.failures.remove(0))
            .or_else(|| {
                self.deliver(key, draft)
                    .err()
                    .map(|_| AttentionReason::MessageInvalid)
            });

        let kind = match failure {
            Some(reason) => {
                self.scheduled.rows[index].attention = Some(reason);
                self.scheduled_mail_changed(key, ScheduledChangeKind::Upsert);
                OutcomeKind::Attention
            }
            None => {
                self.forget_row(index);
                OutcomeKind::Sent
            }
        };

        self.scheduled.outcomes.push((key.clone(), kind));
        self.show_outcomes();
    }

    fn deliver(&mut self, key: &ScheduledKey, draft: StoredDraft) -> Reply<()> {
        let outgoing = self.outgoing(&key.account_id, draft)?;

        self.leave(outgoing, None).map(|_| ())
    }

    /// Lists a message that could not go out when the user sent it.
    pub(super) fn wait_as_scheduled(&mut self, account_id: &AccountId, draft_id: &DraftId) {
        let key = ScheduledKey {
            account_id: account_id.clone(),
            draft_id: draft_id.clone(),
        };
        let now = self.now();
        self.scheduled.rows.push(Row {
            attention: None,
            key: key.clone(),
            revision: NonZeroU32::MIN,
            scheduled_at: now,
        });

        if let Some(draft) = self.find_draft(account_id, draft_id).cloned() {
            self.announce_draft_removal(draft.input);
        }

        self.scheduled_mail_changed(&key, ScheduledChangeKind::Upsert);
        self.send_due(&key, now);
    }

    // ------------------------------------------------------------ Outcomes

    pub fn set_outcome_readiness(&mut self, owner: WindowId, ready: bool) -> Reply<()> {
        self.enter(owner, fallback::SET_SCHEDULED_OUTCOME_READINESS)?;

        if ready {
            self.scheduled.ready = Some(owner);
            self.show_outcomes();
        } else {
            self.release_outcomes(owner);
        }

        Ok(())
    }

    pub(super) fn release_outcomes(&mut self, owner: WindowId) {
        if self.scheduled.ready == Some(owner) {
            self.scheduled.ready = None;
        }
    }

    /// Without a window to show them, outcomes wait for one.
    fn show_outcomes(&mut self) {
        if self.scheduled.ready.is_none() {
            return;
        }

        for (key, kind) in std::mem::take(&mut self.scheduled.outcomes) {
            self.emit(KisaEvent::ScheduledOutcome {
                key,
                intent: OutcomeIntent::Feedback,
                kind,
            });
        }
    }

    // ------------------------------------------------------------ Sample data

    /// A row as if it had been scheduled earlier.
    pub fn add_scheduled(
        &mut self,
        draft: DraftInput,
        scheduled_at: EpochMs,
        attention: Option<AttentionReason>,
    ) {
        let Some(account_id) = draft.account_id.clone() else {
            return;
        };
        let key = ScheduledKey {
            account_id,
            draft_id: draft.id.clone(),
        };
        self.store_draft(draft, Vec::new());
        self.scheduled.rows.push(Row {
            attention,
            key: key.clone(),
            revision: NonZeroU32::MIN,
            scheduled_at,
        });
        self.wait_until_due(&key, scheduled_at);
    }
}
