//! Which messages a conversation is listed by, and where.

use crate::dialects::unique;
use crate::ids::{LabelId, SystemLabel};
use crate::store::{MessageLocation, ThreadLocation};

/// Anything filed by labels: a message, or one copy of it.
pub trait Labelled {
    fn label_ids(&self) -> &[LabelId];

    fn is_in(&self, label: SystemLabel) -> bool {
        self.label_ids().iter().any(|id| *id == label)
    }
}

impl<T: Labelled + ?Sized> Labelled for &T {
    fn label_ids(&self) -> &[LabelId] {
        (**self).label_ids()
    }
}

impl Labelled for Vec<LabelId> {
    fn label_ids(&self) -> &[LabelId] {
        self
    }
}

impl Labelled for MessageLocation {
    fn label_ids(&self) -> &[LabelId] {
        &self.label_ids
    }
}

impl Labelled for ThreadLocation {
    fn label_ids(&self) -> &[LabelId] {
        &self.label_ids
    }
}

/// The messages a conversation is listed by. The list holds one row per conversation, and a row
/// can be in one of Trash, Spam and everywhere else, so when a conversation's messages are split
/// between them, some take no part in its row:
///
/// - A message in Trash, while another message is outside Trash. Mail that arrives in a
///   conversation after it was trashed belongs in the Inbox, as it does in Gmail; listed under
///   Trash it would never be seen.
/// - A message in Spam, while another message is in the Inbox. The same mail, arriving in a
///   conversation that was reported.
///
/// A message in Spam otherwise files the whole conversation there: the user's own replies stay in
/// Sent when a conversation is reported, and those must not take it out of Spam.
///
/// What the rule guarantees is that mail in the Inbox is always listed in the Inbox.
/// `tests/listing.rs` checks that for every way a conversation's messages can be spread.
pub fn listed_messages<M: Labelled>(messages: &[M]) -> Vec<&M> {
    let outside_trash: Vec<&M> = messages
        .iter()
        .filter(|message| !message.is_in(SystemLabel::Trash))
        .collect();

    if outside_trash.is_empty() {
        return messages.iter().collect();
    }

    let outside_spam: Vec<&M> = outside_trash
        .iter()
        .copied()
        .filter(|message| !message.is_in(SystemLabel::Spam))
        .collect();

    if outside_spam
        .iter()
        .any(|message| message.is_in(SystemLabel::Inbox))
    {
        outside_spam
    } else {
        outside_trash
    }
}

/// The labels a message carries, from the copies it is listed by. One message can have several
/// copies (mail to oneself, the same mail delivered twice, a copy another program left in Trash),
/// and each is filed like a message is, so the same rule decides between them: a copy in Trash
/// takes no part while another is outside it, nor one in Spam while another is in the Inbox.
/// Otherwise a copy in Trash would file the one in the Inbox there with it, out of sight. A
/// message with one copy carries that copy's labels.
///
/// In the order the copies give them, each label once.
pub fn labels_of_copies<C: Labelled>(copies: &[C]) -> Vec<LabelId> {
    unique(
        listed_messages(copies)
            .into_iter()
            .flat_map(|copy| copy.label_ids().iter().cloned())
            .collect(),
    )
}

/// The places a conversation's row files it under.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConversationPlaces {
    pub is_in_inbox: bool,
    pub is_in_sent: bool,
    pub is_in_spam: bool,
    pub is_in_trash: bool,
}

/// Where a conversation is listed, by the messages it is listed by.
pub fn conversation_places<M: Labelled>(messages: &[M]) -> ConversationPlaces {
    let listed = listed_messages(messages);
    let any_in = |label| listed.iter().any(|message| message.is_in(label));

    ConversationPlaces {
        is_in_inbox: any_in(SystemLabel::Inbox),
        is_in_sent: any_in(SystemLabel::Sent),
        is_in_spam: any_in(SystemLabel::Spam),
        is_in_trash: any_in(SystemLabel::Trash),
    }
}
