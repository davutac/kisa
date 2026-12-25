//! Which messages can be sent or scheduled. A message is checked when it is scheduled or edited, while the
//! user can put it right, and once more before it is sent, for what an older version stored.

use kisa_contracts::{
    AccountId, DraftInput, DraftKind, MAX_SUBJECT_LENGTH, MessageId, Reply, ScheduledKey,
    SignatureSnapshot, ThreadId, UserError, fallback,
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

/// The key of a draft to send now, or what the user has to change first. Whether it says enough is for
/// the window to judge, since a picture alone can be a message.
pub(super) fn to_sendable(draft: &DraftInput) -> Reply<ScheduledKey> {
    let key = ScheduledKey {
        account_id: draft
            .account_id
            .clone()
            .ok_or("Choose an account to send from")?,
        draft_id: draft.id.clone(),
    };

    if !has_its_context(
        draft.kind,
        draft.message_id.as_ref(),
        draft.thread_id.as_ref(),
    ) {
        return Err(fallback::SEND_MESSAGE.into());
    }

    if !fits(
        draft.signature.as_ref(),
        draft.signature_removed,
        &key.account_id,
    ) {
        return Err("The signature does not match its account".into());
    }

    Recipients::parse(&draft.to, &draft.cc, &draft.bcc)
        .map_err(|error| UserError::new(error.to_string()))?;

    if utf16::is_longer_than(&draft.subject, MAX_SUBJECT_LENGTH) {
        return Err("The subject is too long".into());
    }

    Ok(key)
}

/// The recipients of a stored message, if it can be sent as it is.
pub(super) fn deliverable_recipients(
    draft: &StoredDraft,
    account_id: &AccountId,
) -> Option<Recipients> {
    let is_sendable = has_its_context(
        draft.kind,
        draft.message_id.as_ref(),
        draft.thread_id.as_ref(),
    ) && !utf16::is_longer_than(&draft.subject, MAX_SUBJECT_LENGTH)
        && fits(
            draft.signature.as_ref(),
            draft.signature_removed,
            account_id,
        );

    is_sendable
        .then(|| Recipients::parse(&draft.to, &draft.cc, &draft.bcc).ok())
        .flatten()
}

/// A new message belongs to no conversation, and a reply or forward names its message and
/// conversation.
fn has_its_context(
    kind: DraftKind,
    message_id: Option<&MessageId>,
    thread_id: Option<&ThreadId>,
) -> bool {
    let is_reply = kind != DraftKind::New;

    message_id.is_some() == is_reply && thread_id.is_some() == is_reply
}

/// Whether a signature is the account's own, not empty, and not one the user took out.
fn fits(signature: Option<&SignatureSnapshot>, removed: bool, account_id: &AccountId) -> bool {
    signature.is_none_or(|signature| {
        signature.account_id == *account_id
            && !removed
            && (!trim(&signature.html).is_empty() || !trim(&signature.text).is_empty())
    })
}
