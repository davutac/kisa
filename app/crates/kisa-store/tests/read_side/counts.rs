//! Unread counts, by mailbox, label and account.

use std::collections::BTreeMap;

use kisa_store::reads::read_unread_labels;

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
