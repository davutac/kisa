//! What the main window can show, and what it is called.

use crate::data::label_rows::LabelItem;
use crate::data::labels::label_key;
use kisa_contracts::{AccountId, Mailbox, MailboxPlace};

/// The page in the content column. Settings is a dialog over whichever is there, and a conversation
/// lies over the mailbox, so neither is a page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Page {
    #[default]
    Mailbox,
    Compose,
    Scheduled,
    Templates,
}

/// One mailbox or label in one scope. `None` is every account.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub account_id: Option<AccountId>,
    pub place: MailboxPlace,
}

pub const INBOX: MailboxPlace = MailboxPlace::System(Mailbox::Inbox);

/// Labels compare without regard to case, as the sidebar merges them.
pub fn is_same_place(one: &MailboxPlace, other: &MailboxPlace) -> bool {
    match (one, other) {
        (MailboxPlace::System(one), MailboxPlace::System(other)) => one == other,
        (MailboxPlace::Label(one), MailboxPlace::Label(other)) => {
            label_key(one) == label_key(other)
        }
        _ => false,
    }
}

pub fn mailbox_name(mailbox: Mailbox) -> &'static str {
    match mailbox {
        Mailbox::Inbox => "Inbox",
        Mailbox::Sent => "Sent",
        Mailbox::Spam => "Spam",
        Mailbox::Starred => "Starred",
        Mailbox::Trash => "Trash",
    }
}

/// A mailbox's name, or the label's path.
pub fn place_name(place: &MailboxPlace) -> &str {
    match place {
        MailboxPlace::System(mailbox) => mailbox_name(*mailbox),
        MailboxPlace::Label(label) => label,
    }
}

/// One step of the breadcrumb, after the scope. A step with a place opens it; the last one does not.
#[derive(Clone, Debug, PartialEq)]
pub struct Crumb {
    pub name: String,
    pub place: Option<MailboxPlace>,
}

/// A label's path is split where its ancestors are labels themselves, as the sidebar nests them.
pub fn crumbs(place: &MailboxPlace, labels: &[LabelItem]) -> Vec<Crumb> {
    let MailboxPlace::Label(label) = place else {
        return vec![Crumb {
            name: place_name(place).to_owned(),
            place: None,
        }];
    };
    let mut crumbs = Vec::new();
    let mut start = 0;
    for (at, _) in label.match_indices('/') {
        let key = label_key(&label[..at]);
        if labels.iter().any(|item| item.key == key) {
            crumbs.push(Crumb {
                name: label[start..at].to_owned(),
                place: Some(MailboxPlace::Label(label[..at].to_owned())),
            });
            start = at + 1;
        }
    }
    crumbs.push(Crumb {
        name: label[start..].to_owned(),
        place: None,
    });
    crumbs
}
