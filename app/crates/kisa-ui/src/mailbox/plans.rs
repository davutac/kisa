//! What each action changes, how Undo takes it back, and what is said about both.

use super::actions::{Action, LabelChange};
use crate::data::label_names::{INBOX, STARRED};
use crate::data::pending::Change;
use kisa_contracts::{BulkOperation, LabelId};

pub(super) struct Plan {
    pub change: Change,
    /// Shown with the change, before the server answers.
    pub message: &'static str,
    /// The headline when only some conversations changed, or none.
    pub failure: &'static str,
    pub undo: Option<Reversal>,
}

#[derive(Clone)]
pub(super) struct Reversal {
    pub change: Change,
    pub message: &'static str,
}

fn system_label(name: &str, applied: bool) -> Change {
    Change::SetLabel {
        applied,
        // Conversations list system labels by their id, so it is the name too.
        id: LabelId::new(name).unwrap_or_else(|_| unreachable!("the name is not empty")),
        name: name.to_owned(),
    }
}

fn user_label(label: &LabelChange, applied: bool) -> Change {
    Change::SetLabel {
        applied,
        id: label.id.clone(),
        name: label.name.clone(),
    }
}

/// One conversation and a selection are told apart in every text.
pub(super) fn plan(action: &Action, many: bool) -> Plan {
    let say = |one: &'static str, several: &'static str| if many { several } else { one };
    let (change, message, failure) = match action {
        Action::Archive => (
            system_label(INBOX, false),
            say("Archived conversation", "Archived conversations"),
            say(
                "Could not archive email",
                "Some conversations were not archived",
            ),
        ),
        Action::DeleteForever => (
            Change::DeleteForever,
            say(
                "Conversation permanently deleted",
                "Conversations permanently deleted",
            ),
            say(
                "Could not permanently delete email",
                "Some conversations were not deleted",
            ),
        ),
        Action::MoveToInbox => (
            system_label(INBOX, true),
            "Moved conversation to the inbox",
            "Could not move email to the inbox",
        ),
        Action::NotSpam => (
            Change::MoveToInbox,
            // Not "to the inbox": mail reported from a folder or the archive goes back there on
            // iCloud and other IMAP accounts.
            say(
                "Marked conversation as not spam",
                "Marked conversations as not spam",
            ),
            say(
                "Could not mark email as not spam",
                "Some conversations could not be marked as not spam",
            ),
        ),
        Action::ReportSpam => (
            Change::MoveToSpam,
            say(
                "Reported conversation as spam",
                "Reported conversations as spam",
            ),
            say(
                "Could not report email as spam",
                "Some conversations were not reported as spam",
            ),
        ),
        Action::SetLabel(label) => (
            user_label(label, label.applied),
            if label.applied {
                say("Label added", "Label added to conversations")
            } else {
                say("Label removed", "Label removed from conversations")
            },
            say(
                "Could not update email labels",
                "Some labels were not updated",
            ),
        ),
        Action::SetUnread(is_unread) => (
            Change::SetReadState {
                is_unread: *is_unread,
            },
            if *is_unread {
                say("Marked as unread", "Marked conversations as unread")
            } else {
                say("Marked as read", "Marked conversations as read")
            },
            say(
                "Could not update email",
                "Some conversations were not updated",
            ),
        ),
        Action::SetStarred(is_starred) => (
            system_label(STARRED, *is_starred),
            if *is_starred {
                say("Starred", "Starred conversations")
            } else {
                say("Removed star", "Removed stars from conversations")
            },
            say(
                "Could not update email",
                "Some conversations were not updated",
            ),
        ),
        Action::Trash => (
            Change::Trash,
            say(
                "Moved conversation to trash",
                "Moved conversations to trash",
            ),
            say(
                "Could not move email to trash",
                "Some conversations were not moved to trash",
            ),
        ),
    };
    Plan {
        change,
        message,
        failure,
        undo: reversal(action, say),
    }
}

/// What is said of a change that failed after Kisa was closed and opened again.
pub(crate) fn failure_of(operation: &BulkOperation, many: bool) -> &'static str {
    let action = match operation {
        BulkOperation::DeleteForever => Action::DeleteForever,
        BulkOperation::MoveToInbox => Action::NotSpam,
        BulkOperation::MoveToSpam => Action::ReportSpam,
        BulkOperation::SetReadState { is_unread } => Action::SetUnread(*is_unread),
        BulkOperation::Trash => Action::Trash,
        BulkOperation::SetLabel { applied, label_id } => match (label_id.as_str(), applied) {
            (INBOX, false) => Action::Archive,
            (INBOX, true) => Action::MoveToInbox,
            (STARRED, applied) => Action::SetStarred(*applied),
            (name, applied) => Action::SetLabel(LabelChange {
                applied: *applied,
                id: label_id.clone(),
                name: name.to_owned(),
            }),
        },
    };
    plan(&action, many).failure
}

/// Reading, starring and Move to Inbox are undone by the control that did them, and deleting for good
/// by nothing.
fn reversal(
    action: &Action,
    say: impl Fn(&'static str, &'static str) -> &'static str,
) -> Option<Reversal> {
    let (change, message) = match action {
        Action::Archive => (
            system_label(INBOX, true),
            say(
                "Moved conversation back to the inbox",
                "Moved conversations back to the inbox",
            ),
        ),
        Action::NotSpam => (
            Change::MoveToSpam,
            say(
                "Moved conversation back to spam",
                "Moved conversations back to spam",
            ),
        ),
        Action::ReportSpam | Action::Trash => (
            Change::MoveToInbox,
            say("Restored the conversation", "Restored the conversations"),
        ),
        Action::SetLabel(label) => (
            user_label(label, !label.applied),
            if label.applied {
                say(
                    "Label removed again",
                    "Removed the label from conversations",
                )
            } else {
                say("Label restored", "Restored the label to conversations")
            },
        ),
        Action::DeleteForever
        | Action::MoveToInbox
        | Action::SetStarred(_)
        | Action::SetUnread(_) => return None,
    };
    Some(Reversal { change, message })
}
