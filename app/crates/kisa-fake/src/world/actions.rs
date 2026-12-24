//! Read state, stars, labels, Archive, Trash and Spam, by the rules of `kisa_mail::mutations`.
//!
//! An ordinary server moves copies between folders; Gmail changes the labels of its one copy.

use std::collections::HashSet;

use kisa_contracts::{
    AccountId, BulkOperation, BulkRequest, BulkResult, LabelId, Reply, ThreadKey,
};
use kisa_mail::ids::SystemLabel;
use kisa_mail::listing::Labelled;

use super::FakeWorld;
use super::mail::{Copy, Message};

/// How many conversations are changed, and fail, together.
const BULK_ROUND: usize = 200;
const LABEL_GONE: &str = "This label is no longer available";
const OWN_ONLY: &str = "Only your own messages are in this conversation";

fn is_own_copy(copy: &Copy) -> bool {
    copy.is_in(SystemLabel::Sent) || copy.is_in(SystemLabel::Draft)
}

/// Takes a copy to Trash or Spam, noting where it was.
fn discard(copy: &mut Copy, into: SystemLabel, is_gmail: bool) {
    copy.origin = Some(copy.places());

    if is_gmail {
        let kept: Vec<_> = copy
            .places()
            .into_iter()
            .filter(|label| {
                *label != SystemLabel::Inbox
                    && *label != SystemLabel::Spam
                    && *label != SystemLabel::Trash
            })
            .collect();
        copy.move_to(kept.into_iter().chain([into.into()]));
    } else {
        copy.move_to([into.into()]);
    }
}

fn restore(copy: &mut Copy, is_gmail: bool) {
    let origin = copy.origin.take();

    if is_gmail {
        copy.set(&SystemLabel::Trash.into(), false);
        copy.set(&SystemLabel::Spam.into(), false);
        copy.set(&SystemLabel::Inbox.into(), true);
    } else {
        copy.move_to(origin.unwrap_or_else(|| vec![SystemLabel::Inbox.into()]));
    }
}

impl FakeWorld {
    pub fn act_on_thread(&mut self, key: &ThreadKey, action: &BulkOperation) -> Reply<()> {
        self.act_on(&key.account_id, std::slice::from_ref(key), action)
    }

    /// Applies one action to conversations of one account, all or none of them.
    pub fn act_on(
        &mut self,
        account_id: &AccountId,
        threads: &[ThreadKey],
        action: &BulkOperation,
    ) -> Reply<()> {
        self.require_server(account_id)?;
        let is_gmail = self.is_gmail(account_id);

        if let BulkOperation::SetLabel { label_id, .. } = action {
            self.require_usable_label(account_id, label_id, is_gmail)?;
        }

        self.change_mail(account_id, threads, |world| {
            let mut messages: Vec<_> = world
                .messages
                .iter_mut()
                .filter(|message| threads.iter().any(|key| message.is_in_thread(key)))
                .collect();

            if messages.is_empty() {
                return Ok(());
            }

            change_copies(&mut messages, action, is_gmail)?;

            if *action == BulkOperation::DeleteForever {
                world.messages.retain(|message| !message.copies.is_empty());
            }

            Ok(())
        })
    }

    /// Flags work everywhere, Important only on Gmail, and the rest only while the label exists.
    fn require_usable_label(
        &self,
        account_id: &AccountId,
        label_id: &LabelId,
        is_gmail: bool,
    ) -> Reply<()> {
        let is_system = *label_id == SystemLabel::Inbox
            || *label_id == SystemLabel::Starred
            || *label_id == SystemLabel::Unread
            || (is_gmail && *label_id == SystemLabel::Important);

        if is_system || self.has_label(account_id, label_id) {
            Ok(())
        } else {
            Err(LABEL_GONE.into())
        }
    }

    /// One action over a selection that may span accounts, in rounds of one account. A round fails
    /// whole; conversations with only the user's own mail are set apart from Report spam first, so
    /// they fail alone.
    pub fn bulk_mutate(&mut self, request: &BulkRequest) -> BulkResult {
        let mut result = BulkResult::default();
        let mut accounts: Vec<&AccountId> = Vec::new();

        for key in &request.threads {
            if !accounts.contains(&&key.account_id) {
                accounts.push(&key.account_id);
            }
        }

        for account_id in accounts {
            let mut seen = HashSet::new();
            let threads: Vec<_> = request
                .threads
                .iter()
                .filter(|key| key.account_id == *account_id && seen.insert(&key.thread_id))
                .cloned()
                .collect();

            for round in threads.chunks(BULK_ROUND) {
                let (refused, round): (Vec<_>, Vec<_>) = round
                    .iter()
                    .cloned()
                    .partition(|key| self.is_refused_by_spam(key, &request.operation));
                result.failed.extend(refused);

                if round.is_empty() {
                    continue;
                }

                match self.act_on(account_id, &round, &request.operation) {
                    Ok(()) => result.succeeded.extend(round),
                    Err(_) => result.failed.extend(round),
                }
            }
        }

        result
    }

    fn is_refused_by_spam(&self, key: &ThreadKey, operation: &BulkOperation) -> bool {
        let mut outside_spam = self
            .messages
            .iter()
            .filter(|message| message.is_in_thread(key))
            .flat_map(|message| &message.copies)
            .filter(|copy| !copy.is_in(SystemLabel::Spam))
            .peekable();

        *operation == BulkOperation::MoveToSpam
            && outside_spam.peek().is_some()
            && outside_spam.all(is_own_copy)
    }

    /// Opening an unread conversation reads it.
    pub fn mark_read(&mut self, key: &ThreadKey) {
        let read = BulkOperation::SetReadState { is_unread: false };
        // An account that is gone has nothing to mark.
        let _ = self.act_on_thread(key, &read);
    }
}

fn copies<'a>(messages: &'a mut [&mut Message]) -> impl Iterator<Item = &'a mut Copy> {
    messages
        .iter_mut()
        .flat_map(|message| message.copies.iter_mut())
}

fn change_copies(
    messages: &mut [&mut Message],
    action: &BulkOperation,
    is_gmail: bool,
) -> Reply<()> {
    match action {
        BulkOperation::SetReadState { is_unread } => {
            set_flag(messages, &SystemLabel::Unread.into(), *is_unread);
        }
        BulkOperation::SetLabel { applied, label_id } => {
            set_label(messages, label_id, *applied, is_gmail)?;
        }
        BulkOperation::Trash => {
            for copy in copies(messages).filter(|copy| !copy.is_in(SystemLabel::Trash)) {
                discard(copy, SystemLabel::Trash, is_gmail);
            }
        }
        BulkOperation::MoveToInbox => {
            for copy in copies(messages).filter(|copy| copy.is_discarded()) {
                restore(copy, is_gmail);
            }
        }
        BulkOperation::MoveToSpam => {
            let mut outside: Vec<_> = copies(messages)
                .filter(|copy| !copy.is_in(SystemLabel::Spam))
                .collect();

            if !outside.is_empty() && outside.iter().all(|copy| is_own_copy(copy)) {
                return Err(OWN_ONLY.into());
            }

            for copy in outside.iter_mut().filter(|copy| !is_own_copy(copy)) {
                discard(copy, SystemLabel::Spam, is_gmail);
            }
        }
        BulkOperation::DeleteForever => {
            if !copies(messages).any(|copy| copy.is_discarded()) {
                return Err(
                    "Only conversations in Spam or Trash can be permanently deleted".into(),
                );
            }

            for message in messages {
                message.copies.retain(|copy| !copy.is_discarded());
            }
        }
    }

    Ok(())
}

fn set_flag(messages: &mut [&mut Message], flag: &LabelId, applied: bool) {
    for copy in copies(messages) {
        copy.set(flag, applied);
    }
}

fn set_label(
    messages: &mut [&mut Message],
    label_id: &LabelId,
    applied: bool,
    is_gmail: bool,
) -> Reply<()> {
    if *label_id == SystemLabel::Unread || *label_id == SystemLabel::Starred {
        set_flag(messages, label_id, applied);
        Ok(())
    } else if is_gmail {
        for copy in copies(messages).filter(|copy| !copy.is_discarded()) {
            copy.set(label_id, applied);
        }
        Ok(())
    } else if *label_id == SystemLabel::Inbox {
        set_in_inbox(messages, applied)
    } else {
        for message in messages {
            set_folder(message, label_id, applied);
        }
        Ok(())
    }
}

/// Archives, or takes archived mail back. A copy in no folder's label is in Archive.
fn set_in_inbox(messages: &mut [&mut Message], applied: bool) -> Reply<()> {
    if !applied {
        for copy in copies(messages).filter(|copy| copy.is_in(SystemLabel::Inbox)) {
            copy.move_to([]);
        }
        return Ok(());
    }

    let mut archived: Vec<_> = copies(messages)
        .filter(|copy| copy.places().is_empty())
        .collect();

    if archived.is_empty() {
        return Err("Only archived mail can be moved to the Inbox".into());
    }

    for copy in &mut archived {
        copy.move_to([SystemLabel::Inbox.into()]);
    }

    Ok(())
}

/// Files a copy in a folder, or takes it out: to Archive when it is the only one left.
fn set_folder(message: &mut Message, folder: &LabelId, applied: bool) {
    if applied {
        let first = message.copies.iter().find(|copy| !copy.is_discarded());

        if let Some(first) = first
            && !message.copies.iter().any(|copy| copy.has(folder))
        {
            let mut filed = first.clone();
            filed.move_to([folder.clone()]);
            message.copies.push(filed);
        }
        return;
    }

    let has_other = message
        .copies
        .iter()
        .any(|copy| !copy.has(folder) && !copy.is_discarded());

    if has_other {
        message.copies.retain(|copy| !copy.has(folder));
    } else {
        for copy in message.copies.iter_mut().filter(|copy| copy.has(folder)) {
            copy.move_to([]);
        }
    }
}
