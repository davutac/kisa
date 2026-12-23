//! What a conversation's place allows.
//!
//! It is asked of the places the engine sent with it (as `data::pending` shows them), never worked out
//! from its labels: a folder that a server happens to call Trash is not the Trash.

use super::actions::Action;
use crate::data::label_names::{DRAFT, INBOX, SENT, SPAM, STARRED, TRASH, has};
use kisa_contracts::{LabelId, Mailbox, MailboxPlace, ThreadMessage, ThreadSummary};
use kisa_shared::places::{is_discarded, is_listed_in};

fn is_in_inbox(places: &[String]) -> bool {
    is_listed_in(places, &MailboxPlace::System(Mailbox::Inbox))
}

pub fn can_archive(places: &[String]) -> bool {
    is_in_inbox(places)
}

/// Spam and Trash hold mail on its way out, where Archive and Star do not apply.
pub fn can_star(places: &[String]) -> bool {
    !is_discarded(places)
}

pub fn can_report_spam(places: &[String]) -> bool {
    !is_discarded(places)
}

fn carries(message: &ThreadMessage, name: &str) -> bool {
    message
        .label_ids
        .iter()
        .any(|label: &LabelId| label.as_str() == name)
}

fn is_own(message: &ThreadMessage) -> bool {
    carries(message, SENT) || carries(message, DRAFT)
}

/// Spam is a verdict on other people's mail: a conversation of only the user's own messages has
/// nothing to report.
pub fn has_received_message(messages: &[ThreadMessage]) -> bool {
    messages.iter().any(|message| !is_own(message))
}

/// Whether Move to Inbox has something to bring back: a received message in none of Inbox, Spam and
/// Trash.
pub fn has_archived_message(places: &[String], messages: &[ThreadMessage]) -> bool {
    !is_in_inbox(places)
        && !is_discarded(places)
        && messages.iter().any(|message| {
            !is_own(message)
                && ![INBOX, SPAM, TRASH]
                    .iter()
                    .any(|name| carries(message, name))
        })
}

/// What Delete does: it moves to Trash, or deletes for good what is in Spam or Trash already.
pub fn destructive_action(places: &[String]) -> Action {
    if is_discarded(places) {
        Action::DeleteForever
    } else {
        Action::Trash
    }
}

/// The same for a selection: `None` when its conversations do not agree.
pub fn bulk_destructive_action(threads: &[ThreadSummary]) -> Option<Action> {
    let (first, others) = threads.split_first()?;
    let discarded = is_discarded(&first.places);
    others
        .iter()
        .all(|thread| is_discarded(&thread.places) == discarded)
        .then(|| destructive_action(&first.places))
}

/// A selection's star button stars them all, unless every one has a star already.
pub fn bulk_star_target(threads: &[ThreadSummary]) -> bool {
    !threads.iter().all(|thread| has(&thread.labels, STARRED))
}
