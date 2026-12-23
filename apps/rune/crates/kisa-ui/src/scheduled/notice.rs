//! What a row says of an email that is not simply waiting for its time.

use kisa_contracts::{AttentionReason, DeliveryState, EpochMs, ScheduledSummary};
use kisa_shared::dates::Dates;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Notice {
    /// It is not sent until the user has done something.
    Attention(Option<AttentionReason>),
    Retrying(Option<EpochMs>),
    Sending,
}

impl Notice {
    pub fn of(item: &ScheduledSummary) -> Option<Self> {
        match item.delivery_state {
            DeliveryState::Attention => Some(Self::Attention(item.attention_reason)),
            DeliveryState::Retrying => Some(Self::Retrying(item.next_attempt_at)),
            DeliveryState::Sending => Some(Self::Sending),
            DeliveryState::Scheduled => None,
        }
    }

    pub fn text(self, dates: &Dates, now: EpochMs) -> String {
        match self {
            Self::Attention(reason) => attention(reason).to_owned(),
            Self::Retrying(None) => "Retrying delivery".to_owned(),
            Self::Retrying(Some(at)) => {
                let at = dates.detailed_mail_date(at, now);
                format!("Retrying · next attempt: {at}")
            }
            Self::Sending => "Sending…".to_owned(),
        }
    }
}

fn attention(reason: Option<AttentionReason>) -> &'static str {
    use AttentionReason as R;
    let Some(reason) = reason else {
        return "Review this email before sending";
    };
    match reason {
        R::AccountActionRequired => "Sign in again before this email can be sent",
        R::AttachmentChanged => "An attachment changed after it was scheduled",
        R::AttachmentInvalid => "An attachment is no longer available",
        R::AttachmentMissing => "An attachment is missing",
        R::AttachmentTooLarge => "The attachments are too large",
        R::DeliveryRejected => "The mail server rejected this email",
        R::MessageInvalid => "Review the message before sending",
        R::OutcomeUnknown => "Delivery could not be confirmed; check Sent",
        R::RateLimitExhausted => {
            "Not sent after repeated tries; the mail server was unreachable or asked Kisa to wait"
        }
    }
}
