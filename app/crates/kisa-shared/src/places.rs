//! Where a conversation is listed, by key.
//!
//! This is the rule, and the only one outside SQL: the engine sends its answer with every
//! conversation, and the UI asks whether a place's key is among them, never working it out from the
//! conversation's labels. The cache's page query states the same rule in SQL so that a page is an
//! index scan.

use kisa_contracts::{Mailbox, MailboxPlace};

/// How a place is named in a conversation's `places`. A mailbox is its own key, and a label is
/// tagged, so one called "Trash" is never the Trash mailbox.
///
/// Label case folds as SQLite's `lower()` does, ASCII letters only: the page query matches a label
/// that way, so "Ärzte" and "ärzte" stay two labels on both sides.
pub fn place_key(place: &MailboxPlace) -> String {
    match place {
        MailboxPlace::System(mailbox) => mailbox.as_str().to_owned(),
        MailboxPlace::Label(label) => label_key(label),
    }
}

fn label_key(label: &str) -> String {
    format!("label:{}", label.to_ascii_lowercase())
}

/// Whether a place is among a conversation's `places`.
pub fn is_listed_in(places: &[String], place: &MailboxPlace) -> bool {
    match place {
        MailboxPlace::System(mailbox) => has(places, *mailbox),
        MailboxPlace::Label(label) => places.contains(&label_key(label)),
    }
}

/// In Spam or Trash: mail on its way out, listed nowhere else.
pub fn is_discarded(places: &[String]) -> bool {
    has(places, Mailbox::Spam) || has(places, Mailbox::Trash)
}

fn has(places: &[String], mailbox: Mailbox) -> bool {
    places.iter().any(|place| place == mailbox.as_str())
}

/// What decides where a conversation is listed.
#[derive(Clone, Copy, Debug, Default)]
pub struct ListingFacts<'a> {
    pub is_in_inbox: bool,
    pub is_in_sent: bool,
    pub is_in_spam: bool,
    pub is_in_trash: bool,
    pub is_starred: bool,
    /// The user labels it carries, each by its path.
    pub user_labels: &'a [String],
}

/// The places that list a conversation. Spam and Trash list what they hold. Everywhere else lists
/// a conversation only outside both: the Inbox and Sent by where its mail is, Starred and a label
/// by what it carries, whether or not it is in the Inbox.
pub fn listing_places(facts: &ListingFacts<'_>) -> Vec<String> {
    let mailboxes: &[(bool, Mailbox)] = if facts.is_in_spam || facts.is_in_trash {
        &[
            (facts.is_in_spam, Mailbox::Spam),
            (facts.is_in_trash, Mailbox::Trash),
        ]
    } else {
        &[
            (facts.is_in_inbox, Mailbox::Inbox),
            (facts.is_in_sent, Mailbox::Sent),
            (facts.is_starred, Mailbox::Starred),
        ]
    };
    let mut places: Vec<String> = mailboxes
        .iter()
        .filter(|(is_listed, _)| *is_listed)
        .map(|(_, mailbox)| mailbox.as_str().to_owned())
        .collect();

    if !is_discarded(&places) {
        for label in facts.user_labels.iter().filter(|label| !label.is_empty()) {
            let key = label_key(label);

            if !places.contains(&key) {
                places.push(key);
            }
        }
    }

    places
}
