//! Unread counts, by mailbox, label and account.

use std::collections::BTreeMap;

use kisa_contracts::UnreadCounts;
use kisa_store::reads::{read_unread_badge_count, read_unread_counts, read_unread_labels};

use crate::support::{ONE, TWO, TestDb, accounts, thread};

type ByLabel = BTreeMap<(String, String), u32>;

/// Unread conversations by account and label, and by account.
async fn labels(test: &TestDb, scope: &[&str]) -> (ByLabel, BTreeMap<String, u32>) {
    let counts = read_unread_labels(&test.db, &accounts(scope))
        .await
        .unwrap();
    let labels = counts
        .labels
        .into_iter()
        .map(|count| ((count.account_id.into(), count.label), count.count))
        .collect();
    let accounts = counts
        .accounts
        .into_iter()
        .map(|count| (count.account_id.into(), count.count))
        .collect();

    (labels, accounts)
}

fn by_label<const N: usize>(counts: [(&str, &str, u32); N]) -> ByLabel {
    counts
        .into_iter()
        .map(|(account, label, count)| ((account.to_owned(), label.to_owned()), count))
        .collect()
}

#[tokio::test]
async fn a_label_counts_its_unread_conversations_as_its_place_lists_them() {
    let test = TestDb::open();
    test.add_threads([
        thread(ONE, "1", &["INBOX", "u:Work"]).unread(),
        thread(ONE, "2", &["u:Work"]).unread(),
        thread(
            ONE,
            "3",
            &["INBOX", "IMPORTANT", "UNREAD", "u:Bills/Steuer"],
        )
        .unread(),
        thread(ONE, "4", &["INBOX", "u:Read"]),
        thread(ONE, "5", &["SPAM", "u:Work"]).unread(),
        thread(ONE, "6", &["TRASH", "u:Work"]).unread(),
    ])
    .await;

    let (labels, _) = labels(&test, &[ONE, TWO]).await;
    assert_eq!(
        labels,
        by_label([(ONE, "Bills/Steuer", 1), (ONE, "Work", 2)])
    );
}

#[tokio::test]
async fn labels_are_counted_for_each_account_asked_about() {
    let test = TestDb::open();
    test.add_threads([
        thread(ONE, "same", &["u:Shared"]).unread(),
        thread(TWO, "same", &["u:Shared", "u:Other"]).unread(),
        thread(TWO, "read", &["u:Shared"]),
    ])
    .await;

    assert_eq!(
        labels(&test, &[ONE, TWO]).await.0,
        by_label([(ONE, "Shared", 1), (TWO, "Other", 1), (TWO, "Shared", 1)])
    );
    assert_eq!(
        labels(&test, &[TWO]).await.0,
        by_label([(TWO, "Other", 1), (TWO, "Shared", 1)])
    );
    assert!(labels(&test, &[]).await.0.is_empty());
}

#[tokio::test]
async fn an_accounts_total_counts_a_conversation_once() {
    let test = TestDb::open();
    test.add_threads([
        thread(ONE, "1", &["INBOX", "u:Work", "u:Bills"]).unread(),
        thread(ONE, "2", &["u:Work"]).unread(),
        thread(ONE, "3", &["INBOX"]).unread(),
        thread(TWO, "1", &["u:Work"]).unread(),
    ])
    .await;

    let (_, accounts) = labels(&test, &[ONE, TWO]).await;
    assert_eq!(
        accounts,
        BTreeMap::from([(ONE.to_owned(), 2), (TWO.to_owned(), 1)])
    );
}

#[tokio::test]
async fn the_inbox_and_spam_are_counted_apart_for_the_accounts_asked_about() {
    let test = TestDb::open();
    test.add_threads([
        thread(ONE, "1", &["INBOX"]).unread(),
        thread(ONE, "2", &["INBOX"]).unread(),
        thread(ONE, "3", &["INBOX"]),
        thread(ONE, "4", &["u:Archive"]).unread(),
        thread(ONE, "5", &["INBOX", "TRASH"]).unread(),
        thread(ONE, "6", &["INBOX", "SPAM"]).unread(),
        thread(ONE, "7", &["SPAM"]),
        thread(TWO, "1", &["INBOX"]).unread(),
        thread(TWO, "6", &["SPAM"]).unread(),
    ])
    .await;
    let count = async |scope: &[&str]| {
        read_unread_counts(&test.db, &accounts(scope))
            .await
            .unwrap()
    };

    assert_eq!(count(&[ONE]).await, UnreadCounts { inbox: 2, spam: 1 });
    assert_eq!(count(&[ONE, TWO]).await, UnreadCounts { inbox: 3, spam: 2 });
    assert_eq!(count(&[]).await, UnreadCounts::default());
}

#[tokio::test]
async fn the_badge_leaves_out_what_a_disconnected_account_left_behind() {
    let test = TestDb::open();
    test.add_account(ONE).await;
    test.add_threads([
        thread(ONE, "1", &["INBOX"]).unread(),
        thread(ONE, "2", &["SPAM"]).unread(),
        thread(TWO, "1", &["INBOX"]).unread(),
    ])
    .await;

    assert_eq!(read_unread_badge_count(&test.db).await.unwrap(), 1);
}
