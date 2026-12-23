//! Mail in the Inbox is listed in the Inbox, for every way a conversation can be spread.

use kisa_mail::ids::{LabelId, SystemLabel};
use kisa_mail::listing::{Labelled, conversation_places, labels_of_copies, listed_messages};

type Message = Vec<LabelId>;

const PLACES: [SystemLabel; 4] = [
    SystemLabel::Inbox,
    SystemLabel::Sent,
    SystemLabel::Spam,
    SystemLabel::Trash,
];

fn labels(labels: &[SystemLabel]) -> Message {
    labels.iter().map(|&label| label.into()).collect()
}

/// Every set of places one message can be in.
fn messages() -> Vec<Message> {
    (0..1_u32 << PLACES.len())
        .map(|bits| {
            PLACES
                .into_iter()
                .enumerate()
                .filter(|(index, _)| bits >> index & 1 == 1)
                .map(|(_, place)| place.into())
                .collect()
        })
        .collect()
}

/// `groups` with each of `items` added to each of them.
fn extended<T: Clone>(groups: &[Vec<T>], items: &[T]) -> Vec<Vec<T>> {
    groups
        .iter()
        .flat_map(|group| {
            items
                .iter()
                .map(move |item| [group.as_slice(), std::slice::from_ref(item)].concat())
        })
        .collect()
}

/// Every conversation of one to `most` such messages.
fn conversations(most: usize) -> Vec<Vec<Message>> {
    let messages = messages();
    let mut longest = extended(&[Vec::new()], &messages);
    let mut all = longest.clone();

    for _ in 1..most {
        longest = extended(&longest, &messages);
        all.extend(longest.iter().cloned());
    }

    all
}

/// In the Inbox on the server: there, and neither deleted nor reported.
fn is_inbox_mail(message: &Message) -> bool {
    message.is_in(SystemLabel::Inbox)
        && !message.is_in(SystemLabel::Trash)
        && !message.is_in(SystemLabel::Spam)
}

fn is_reported(message: &Message) -> bool {
    message.is_in(SystemLabel::Spam) && !message.is_in(SystemLabel::Trash)
}

/// The condition the Inbox list, its unread count and notifications use.
fn is_listed_in_inbox(conversation: &[Message]) -> bool {
    let places = conversation_places(conversation);

    places.is_in_inbox && !places.is_in_spam && !places.is_in_trash
}

/// The failure this guards against: a message arrives in a conversation that was trashed or
/// reported, and Kisa files it out of sight.
#[test]
fn conversations_with_mail_in_the_inbox_are_listed_there() {
    for conversation in conversations(3) {
        if conversation.iter().any(is_inbox_mail) {
            assert!(is_listed_in_inbox(&conversation), "{conversation:?}");
        }
    }
}

#[test]
fn an_inbox_conversation_never_shows_a_message_from_trash_or_spam() {
    for conversation in conversations(3) {
        if is_listed_in_inbox(&conversation) {
            assert!(
                listed_messages(&conversation)
                    .iter()
                    .all(|message| !message.is_in(SystemLabel::Trash)
                        && !message.is_in(SystemLabel::Spam)),
                "{conversation:?}"
            );
        }
    }
}

#[test]
fn a_conversation_all_in_trash_is_listed_there_with_all_of_it() {
    for conversation in conversations(3) {
        if conversation
            .iter()
            .all(|message| message.is_in(SystemLabel::Trash))
        {
            assert!(
                conversation_places(&conversation).is_in_trash,
                "{conversation:?}"
            );
            assert_eq!(listed_messages(&conversation).len(), conversation.len());
        }
    }
}

/// Reporting spam leaves the user's own replies in Sent.
#[test]
fn a_reported_conversation_stays_in_spam_while_none_of_it_is_in_the_inbox() {
    for conversation in conversations(3) {
        if !conversation.iter().any(is_inbox_mail) && conversation.iter().any(is_reported) {
            assert!(
                conversation_places(&conversation).is_in_spam,
                "{conversation:?}"
            );
        }
    }
}

#[test]
fn every_conversation_is_listed_by_a_message_and_settles() {
    for conversation in conversations(3) {
        let listed = listed_messages(&conversation);

        assert!(!listed.is_empty(), "{conversation:?}");
        assert_eq!(listed_messages(&listed).len(), listed.len());
    }
}

// One message can have several copies: mail to oneself, a list echoing a post, the same mail
// delivered twice, a copy another program left behind. Each copy is filed like a message is, and
// the message carries the labels of the copies it is listed by.

#[test]
fn a_message_with_one_copy_carries_that_copys_labels() {
    for copy in messages() {
        assert_eq!(labels_of_copies(std::slice::from_ref(&copy)), copy);
    }
}

/// The failure this guards against: one copy of a message is in Trash or Spam, and it files the
/// copy in the Inbox out of sight with it.
#[test]
fn a_copy_in_the_inbox_lists_its_conversation_there() {
    let copy_sets = conversations(2);
    let mut alone_or_paired = extended(&[Vec::new()], &copy_sets);
    alone_or_paired.extend(extended(&alone_or_paired, &copy_sets));

    for conversation in alone_or_paired {
        if conversation.iter().flatten().any(is_inbox_mail) {
            let messages: Vec<Message> = conversation
                .iter()
                .map(|copies| labels_of_copies(copies))
                .collect();

            assert!(is_listed_in_inbox(&messages), "{conversation:?}");
        }
    }
}

#[test]
fn a_message_stays_in_trash_or_spam_until_a_copy_is_elsewhere() {
    for copies in conversations(2) {
        let message = labels_of_copies(&copies);

        if copies.iter().all(|copy| copy.is_in(SystemLabel::Trash)) {
            assert!(message.is_in(SystemLabel::Trash), "{copies:?}");
        }

        // Reporting mail to oneself leaves its copy in Sent, which must not take the message out
        // of Spam.
        if !copies.iter().any(is_inbox_mail) && copies.iter().any(is_reported) {
            assert!(message.is_in(SystemLabel::Spam), "{copies:?}");
        }
    }

    assert_eq!(
        labels_of_copies(&[labels(&[SystemLabel::Spam]), labels(&[SystemLabel::Sent])]),
        labels(&[SystemLabel::Spam, SystemLabel::Sent])
    );
}

#[test]
fn a_copy_in_trash_or_spam_beside_one_in_the_inbox_gives_no_labels() {
    let unread_inbox = labels(&[SystemLabel::Inbox, SystemLabel::Unread]);

    assert_eq!(
        labels_of_copies(&[unread_inbox.clone(), labels(&[SystemLabel::Trash])]),
        unread_inbox
    );
    assert_eq!(
        labels_of_copies(&[
            labels(&[SystemLabel::Spam, SystemLabel::Unread]),
            labels(&[SystemLabel::Inbox])
        ]),
        labels(&[SystemLabel::Inbox])
    );
}
