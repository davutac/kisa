//! What labels are called and how they are ordered.
//!
//! Conversations carry their labels by name: a system label by its reserved id (`INBOX`), a label of
//! the user's by the name its owner typed.

use kisa_contracts::{Label, LabelKind};
use kisa_text::collate::{Collation, CollationOptions, Sensitivity};
use std::cmp::Ordering;

pub const INBOX: &str = "INBOX";
pub const SENT: &str = "SENT";
pub const SPAM: &str = "SPAM";
pub const STARRED: &str = "STARRED";
pub const TRASH: &str = "TRASH";
pub const UNREAD: &str = "UNREAD";
pub const DRAFT: &str = "DRAFT";

const SYSTEM: [(&str, &str); 8] = [
    (DRAFT, "Drafts"),
    ("IMPORTANT", "Important"),
    (INBOX, "Inbox"),
    (SENT, "Sent"),
    (SPAM, "Spam"),
    (STARRED, "Starred"),
    (TRASH, "Trash"),
    (UNREAD, "Unread"),
];

/// Whether a conversation's label is one of the reserved ids. They are compared exactly, so that a
/// label a user named "Inbox" stays theirs.
pub fn is_system(label: &str) -> bool {
    SYSTEM.iter().any(|(id, _)| *id == label)
}

/// What to write on screen.
pub fn display(label: &str) -> &str {
    let id = label.to_uppercase();
    SYSTEM
        .iter()
        .find(|(system, _)| *system == id)
        .map_or(label, |(_, name)| name)
}

/// The order of names for a language: numbers by value, without regard to case or accents.
pub fn order(locale: &str) -> Collation {
    Collation::new(
        locale,
        CollationOptions {
            sensitivity: Sensitivity::Base,
            numeric: true,
        },
    )
}

pub fn compare(order: &Collation, one: &str, other: &str) -> Ordering {
    order.compare(display(one), display(other))
}

/// System labels first, then by name.
pub fn sort_names(order: &Collation, labels: &mut [String]) {
    labels.sort_by(|one, other| {
        is_system(other)
            .cmp(&is_system(one))
            .then_with(|| compare(order, one, other))
    });
}

pub(super) fn sort_catalog(order: &Collation, labels: &mut [Label]) {
    let system = |label: &Label| label.kind == LabelKind::System || is_system(&label.name);
    labels.sort_by(|one, other| {
        system(other)
            .cmp(&system(one))
            .then_with(|| compare(order, &one.name, &other.name))
    });
}

/// `labels` with one added or taken out.
pub fn with_state(labels: &[String], label: &str, applied: bool) -> Vec<String> {
    let mut labels = labels.to_vec();
    if !applied {
        labels.retain(|other| other != label);
    } else if !has(&labels, label) {
        labels.push(label.to_owned());
    }
    labels
}

pub fn has(labels: &[String], label: &str) -> bool {
    labels.iter().any(|other| other == label)
}
