//! Mail that is sent later.

use std::num::NonZeroU32;

use crate::ids::{AccountId, DraftId, EpochMs};
use crate::mail::{Draft, DraftInput, MAX_SUBJECT_LENGTH, validate_attachment_count};
use crate::validation::{Validity, at_most, not_empty, not_empty_if_given, require};

pub const SCHEDULED_PAGE_SIZE: usize = 50;
pub const MAX_SCHEDULED_PREVIEW_LENGTH: usize = 240;
/// Bounds one request. It is not a limit on how many accounts a user may have.
pub const MAX_SCHEDULED_SCOPE_ACCOUNTS: usize = 1000;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ScheduledKey {
    pub account_id: AccountId,
    pub draft_id: DraftId,
}

named_enum! {
    /// Why a scheduled email waits for the user.
    pub enum AttentionReason {
        AccountActionRequired = "account-action-required",
        AttachmentChanged = "attachment-changed",
        AttachmentInvalid = "attachment-invalid",
        AttachmentMissing = "attachment-missing",
        AttachmentTooLarge = "attachment-too-large",
        DeliveryRejected = "delivery-rejected",
        MessageInvalid = "message-invalid",
        /// It may have been sent: the connection ended before the server answered.
        OutcomeUnknown = "outcome-unknown",
        RateLimitExhausted = "rate-limit-exhausted",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeliveryState {
    Attention,
    Retrying,
    Scheduled,
    Sending,
}

/// An attachment as a list shows it: no path and no capability.
#[derive(Clone, PartialEq, Eq)]
pub struct ScheduledAttachment {
    pub filename: String,
    pub media_type: String,
}

redacted_debug!(ScheduledAttachment { media_type });

#[derive(Clone, PartialEq, Eq)]
pub struct ScheduledSummary {
    pub key: ScheduledKey,
    pub attachments: Vec<ScheduledAttachment>,
    pub attention_reason: Option<AttentionReason>,
    pub delivery_state: DeliveryState,
    /// A reply or forward that could not go out when the user sent it. It is edited in its
    /// conversation, where canceling it puts it back.
    pub is_reply: bool,
    pub next_attempt_at: Option<EpochMs>,
    /// At most [`MAX_SCHEDULED_PREVIEW_LENGTH`] units of the body's text.
    pub preview: String,
    pub recipients: Vec<String>,
    pub revision: NonZeroU32,
    pub scheduled_at: EpochMs,
    pub subject: String,
}

redacted_debug!(ScheduledSummary {
    key,
    attention_reason,
    delivery_state,
    next_attempt_at,
    revision,
    scheduled_at,
});

impl ScheduledSummary {
    pub fn validate(&self) -> Validity {
        validate_attachment_count(self.attachments.len())?;
        for attachment in &self.attachments {
            not_empty(&attachment.filename)?;
            not_empty(&attachment.media_type)?;
        }
        at_most(&self.preview, MAX_SCHEDULED_PREVIEW_LENGTH)?;
        at_most(&self.subject, MAX_SUBJECT_LENGTH)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScheduledPageRequest {
    pub account_ids: Vec<AccountId>,
    /// The previous page's `next_cursor`, unread.
    pub cursor: Option<String>,
}

impl ScheduledPageRequest {
    pub fn validate(&self) -> Validity {
        validate_scheduled_scope(&self.account_ids)?;
        not_empty_if_given(self.cursor.as_deref())
    }
}

/// The accounts a scheduled mail query may cover at once.
pub fn validate_scheduled_scope(account_ids: &[AccountId]) -> Validity {
    require(account_ids.len() <= MAX_SCHEDULED_SCOPE_ACCOUNTS)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScheduledPage {
    /// At most [`SCHEDULED_PAGE_SIZE`].
    pub items: Vec<ScheduledSummary>,
    pub next_cursor: Option<String>,
}

impl ScheduledPage {
    pub fn validate(&self) -> Validity {
        require(self.items.len() <= SCHEDULED_PAGE_SIZE)?;
        self.items.iter().try_for_each(ScheduledSummary::validate)?;
        not_empty_if_given(self.next_cursor.as_deref())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScheduledAttention {
    /// How many wait for the user.
    pub count: u32,
    /// Whether the scope has any scheduled mail at all.
    pub has_scheduled_mail: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScheduleRequest {
    pub key: ScheduledKey,
    pub draft: DraftInput,
    pub scheduled_at: EpochMs,
}

impl ScheduleRequest {
    pub fn validate(&self) -> Validity {
        self.draft.validate()
    }
}

/// A scheduled email open for editing. This does not hold it back: when it is due it is sent as
/// stored, and the editor's next action is refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScheduledEditSession {
    pub draft: Draft,
    pub item: ScheduledSummary,
}

/// `allow_possible_duplicate` says the user was told the email may already have been sent and
/// chose to send it anyway.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(
    clippy::large_enum_variant,
    reason = "few exist at once, so matching without a box matters more"
)]
pub enum ScheduledEditAction {
    Save {
        draft: DraftInput,
    },
    Reschedule {
        allow_possible_duplicate: bool,
        draft: DraftInput,
        scheduled_at: EpochMs,
    },
    SendNow {
        allow_possible_duplicate: bool,
        draft: DraftInput,
    },
    Discard,
}

impl ScheduledEditAction {
    pub fn validate(&self) -> Validity {
        match self {
            Self::Save { draft } | Self::Reschedule { draft, .. } | Self::SendNow { draft, .. } => {
                draft.validate()
            }
            Self::Discard => Ok(()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(
    clippy::large_enum_variant,
    reason = "few exist at once, so matching without a box matters more"
)]
pub enum ScheduledEditResult {
    Finished,
    /// Nothing changed: the email may already have been sent, and the request did not carry the
    /// user's acknowledgement. The service decides this from the stored outcome, because an open
    /// editor can be older than the attempt that left it unknown. Ask, then repeat with
    /// `allow_possible_duplicate`.
    PossibleDuplicate,
    /// Still being edited; this is the state to go on from.
    Saved(ScheduledEditSession),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScheduledChangeKind {
    Remove,
    Upsert,
}

/// Why the main window hears of an outcome.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutcomeIntent {
    /// It happened while the window was visible: say so in passing.
    Feedback,
    /// The user clicked the notification: show the email.
    Open,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutcomeKind {
    Attention,
    Sent,
}
