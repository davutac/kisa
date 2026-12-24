//! Which messages can be scheduled. A message is checked when it is scheduled or edited, while the
//! user can put it right, and once more before it is sent, for what an older version stored.

use kisa_contracts::{
    AccountId, DraftInput, DraftKind, MAX_SUBJECT_LENGTH, Reply, ScheduledKey, SignatureSnapshot,
    UserError,
};
use kisa_store::drafts::StoredDraft;
use kisa_text::utf16;
use kisa_text::whitespace::trim;

use crate::mail_send::{Recipients, RecipientsError};

/// The draft as it will be stored, or what the user has to change first.
pub(super) fn to_deliverable(key: &ScheduledKey, mut draft: DraftInput) -> Reply<DraftInput> {
    let is_of_key = draft.id == key.draft_id
        && draft.account_id.as_ref() == Some(&key.account_id)
        && draft.kind == DraftKind::New
        && draft.thread_id.is_none()
        && draft.message_id.is_none()
        && fits(
            draft.signature.as_ref(),
            draft.signature_removed,
            &key.account_id,
        );

    if !is_of_key {
        return Err("The scheduled draft does not match its account".into());
    }

    Recipients::parse(&draft.to, &draft.cc, &draft.bcc).map_err(|error| match error {
        RecipientsError::None => UserError::from("Add at least one recipient before scheduling"),
        RecipientsError::Invalid(_) => UserError::new(error.to_string()),
    })?;

    let subject = trim(&draft.subject);

    if subject.is_empty() {
        return Err("Add a subject before scheduling".into());
    }

    if utf16::is_longer_than(subject, MAX_SUBJECT_LENGTH) {
        return Err("The subject is too long".into());
    }

    if trim(&draft.body.text).is_empty() {
        return Err("Add a message before scheduling".into());
    }

    draft.subject = subject.to_owned();

    Ok(draft)
}

/// The recipients of a stored message, if it can be sent as it is.
pub(super) fn deliverable_recipients(
    draft: &StoredDraft,
    account_id: &AccountId,
) -> Option<Recipients> {
    let is_sendable = draft.kind == DraftKind::New
        && draft.message_id.is_none()
        && draft.thread_id.is_none()
        && !draft.subject.is_empty()
        && trim(&draft.subject) == draft.subject
        && !utf16::is_longer_than(&draft.subject, MAX_SUBJECT_LENGTH)
        && !trim(&draft.body.text).is_empty()
        && fits(
            draft.signature.as_ref(),
            draft.signature_removed,
            account_id,
        );

    is_sendable
        .then(|| Recipients::parse(&draft.to, &draft.cc, &draft.bcc).ok())
        .flatten()
}

/// Whether a signature is the account's own, not empty, and not one the user took out.
fn fits(signature: Option<&SignatureSnapshot>, removed: bool, account_id: &AccountId) -> bool {
    signature.is_none_or(|signature| {
        signature.account_id == *account_id
            && !removed
            && (!trim(&signature.html).is_empty() || !trim(&signature.text).is_empty())
    })
}
