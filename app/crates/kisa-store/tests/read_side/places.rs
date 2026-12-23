//! A conversation is sent with the places that list it, and a page is chosen in SQL. A window lists
//! a live update by those places, so the two must agree on every row, or a row would be in one list
//! after a page and in another after an event.

use std::collections::BTreeSet;

use kisa_contracts::{Mailbox, MailboxPlace, ThreadPageRequest};
use kisa_shared::places::{ListingFacts, listing_places, place_key};

use crate::support::{ONE, TestDb, Thread, accounts, thread, walk};

/// What a row can carry besides where its mail is.
const LABEL_SETS: [&[&str]; 10] = [
    &[],
    &["STARRED"],
    &["u:Work"],
    &["u:work", "STARRED"],
    &["u:WORK/Clients"],
    &["u:Ärzte"],
    &["u:ärzte"],
    // Folders a server names like a mailbox, and a star's name as a label.
    &["u:TRASH"],
    &["u:Inbox"],
    &["u:STARRED"],
];

fn places() -> Vec<MailboxPlace> {
    let mailboxes = Mailbox::ALL.iter().copied().map(MailboxPlace::System);
    let labels = [
        "Work",
        "work/clients",
        "Ärzte",
        "ärzte",
        "Trash",
        "INBOX",
        "Starred",
    ];

    mailboxes
        .chain(labels.map(|label| MailboxPlace::Label(label.to_owned())))
        .collect()
}

/// Every way a row's four projections can be set, with each label set.
fn every_row() -> Vec<Thread> {
    (0..16)
        .flat_map(|flags| {
            LABEL_SETS
                .iter()
                .enumerate()
                .map(move |(index, labels)| Thread {
                    is_in_inbox: flags & 1 != 0,
                    is_in_sent: flags & 2 != 0,
                    is_in_spam: flags & 4 != 0,
                    is_in_trash: flags & 8 != 0,
                    ..thread(ONE, format!("row-{flags}-{index}"), labels)
                })
        })
        .collect()
}

fn places_by_rule(row: &Thread) -> Vec<String> {
    let user_labels: Vec<String> = row
        .labels
        .iter()
        .filter_map(|label| label.strip_prefix("u:"))
        .map(str::to_owned)
        .collect();

    listing_places(&ListingFacts {
        is_in_inbox: row.is_in_inbox,
        is_in_sent: row.is_in_sent,
        is_in_spam: row.is_in_spam,
        is_in_trash: row.is_in_trash,
        is_starred: row.labels.contains(&"STARRED"),
        user_labels: &user_labels,
    })
}

#[tokio::test]
async fn the_page_query_lists_a_row_in_exactly_the_places_sent_with_it() {
    let test = TestDb::open();
    test.add_threads(every_row()).await;

    for place in places() {
        let key = place_key(&place);
        let request = ThreadPageRequest {
            account_ids: accounts(&[ONE]),
            mailbox: Some(place),
            ..ThreadPageRequest::default()
        };
        let mut paged = BTreeSet::new();

        for thread in walk(&test, request).await {
            assert!(thread.places.contains(&key), "a row sent without {key}");
            assert!(paged.insert(thread.thread_id.as_str().to_owned()));
        }

        let by_rule: BTreeSet<String> = every_row()
            .iter()
            .filter(|row| places_by_rule(row).contains(&key))
            .map(|row| row.id.clone())
            .collect();

        // No place agrees by listing nothing.
        assert!(!by_rule.is_empty(), "{key} lists nothing");
        assert_eq!(paged, by_rule, "{key}");
    }
}
