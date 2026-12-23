//! Pages of mailboxes and labels.

use kisa_contracts::{Mailbox, MailboxPlace, ThreadPageRequest};
use kisa_store::reads::{read_thread_page, read_thread_summaries};

use crate::support::{ONE, TWO, TestDb, account, accounts, key, names, thread, walk};

fn label(name: &str) -> MailboxPlace {
    MailboxPlace::Label(name.to_owned())
}

async fn list(test: &TestDb, place: MailboxPlace, scope: &[&str]) -> Vec<String> {
    let request = ThreadPageRequest {
        account_ids: accounts(scope),
        mailbox: Some(place),
        ..ThreadPageRequest::default()
    };

    names(&read_thread_page(&test.db, request).await.unwrap().threads)
}

#[tokio::test]
async fn a_label_lists_its_conversations_in_or_out_of_the_inbox() {
    let test = TestDb::open();
    test.add_threads([
        thread(ONE, "inbox", &["INBOX", "u:Work"]).at(3_000),
        thread(ONE, "archived", &["u:Work"]).at(2_000),
        thread(ONE, "sent", &["SENT", "u:Work"]).at(1_000),
        thread(ONE, "unlabelled", &["INBOX"]).at(4_000),
    ])
    .await;

    assert_eq!(
        list(&test, label("Work"), &[ONE, TWO]).await,
        [
            "one@example.com:inbox",
            "one@example.com:archived",
            "one@example.com:sent"
        ]
    );
    // The Inbox itself leaves archived mail out, and mail only in Sent.
    assert_eq!(
        list(&test, MailboxPlace::System(Mailbox::Inbox), &[ONE, TWO]).await,
        ["one@example.com:unlabelled", "one@example.com:inbox"]
    );
}

#[tokio::test]
async fn starred_conversations_are_listed_wherever_they_are_outside_spam_and_trash() {
    let test = TestDb::open();
    test.add_threads([
        thread(ONE, "inbox", &["INBOX", "STARRED"]).at(5_000),
        thread(TWO, "archived", &["STARRED"]).at(4_000),
        thread(ONE, "plain", &["INBOX"]).at(3_000),
        thread(ONE, "spam", &["SPAM", "STARRED"]).at(2_000),
        // A user label named like the system one is not a star.
        thread(ONE, "named", &["u:STARRED"]).at(1_000),
    ])
    .await;
    let starred = MailboxPlace::System(Mailbox::Starred);

    assert_eq!(
        list(&test, starred.clone(), &[ONE, TWO]).await,
        ["one@example.com:inbox", "two@example.com:archived"]
    );
    assert_eq!(
        list(&test, starred, &[TWO]).await,
        ["two@example.com:archived"]
    );
}

#[tokio::test]
async fn a_label_matches_whatever_its_case_but_not_its_children() {
    let test = TestDb::open();
    test.add_threads([
        thread(ONE, "upper", &["u:Work"]).at(3_000),
        thread(TWO, "lower", &["u:work"]).at(2_000),
        thread(ONE, "child", &["u:Work/Clients"]).at(1_000),
        thread(ONE, "doctors", &["u:Ärzte"]),
        thread(ONE, "overview", &["u:Übersicht/Ärzte"]),
    ])
    .await;
    let both = [ONE, TWO];

    assert_eq!(
        list(&test, label("WORK"), &both).await,
        ["one@example.com:upper", "two@example.com:lower"]
    );
    assert_eq!(
        list(&test, label("work/clients"), &both).await,
        ["one@example.com:child"]
    );
    assert_eq!(
        list(&test, label("Ärzte"), &both).await,
        ["one@example.com:doctors"]
    );
    assert_eq!(
        list(&test, label("Übersicht/Ärzte"), &both).await,
        ["one@example.com:overview"]
    );
}

#[tokio::test]
async fn a_folder_named_like_a_mailbox_is_that_folder() {
    let test = TestDb::open();
    test.add_threads([
        thread(ONE, "folder", &["u:Spam"]).at(2_000),
        thread(ONE, "junk", &["SPAM", "u:Work"]),
        thread(ONE, "trash", &["TRASH", "u:Work"]),
    ])
    .await;

    assert_eq!(
        list(&test, label("Spam"), &[ONE]).await,
        ["one@example.com:folder"]
    );
    assert_eq!(
        list(&test, MailboxPlace::System(Mailbox::Spam), &[ONE]).await,
        ["one@example.com:junk"]
    );
    assert!(list(&test, label("Work"), &[ONE]).await.is_empty());
}

#[tokio::test]
async fn accounts_with_the_same_thread_ids_stay_apart() {
    let test = TestDb::open();
    test.add_threads([
        thread(ONE, "shared", &["INBOX", "u:Work"]).at(2_000),
        thread(TWO, "shared", &["INBOX", "u:Work"]).at(1_000),
    ])
    .await;

    for place in [label("Work"), MailboxPlace::System(Mailbox::Inbox)] {
        assert_eq!(
            list(&test, place.clone(), &[TWO]).await,
            ["two@example.com:shared"]
        );
        assert!(list(&test, place, &[]).await.is_empty());
    }

    let updated =
        read_thread_summaries(&test.db, &account(TWO), &[key(TWO, "shared").thread_id]).await;

    assert_eq!(names(&updated.unwrap()), ["two@example.com:shared"]);
}

#[tokio::test]
async fn a_sparse_label_gives_full_pages() {
    let test = TestDb::open();
    test.add_threads((0..160).map(|index| {
        let labels: &[&str] = if index % 3 == 0 {
            &["u:Rare"]
        } else {
            &["INBOX"]
        };

        thread(ONE, format!("t{index:03}"), labels).at(10_000 - index)
    }))
    .await;
    let request = ThreadPageRequest {
        account_ids: accounts(&[ONE]),
        mailbox: Some(label("Rare")),
        ..ThreadPageRequest::default()
    };

    let first = read_thread_page(&test.db, request.clone()).await.unwrap();
    assert_eq!(first.threads.len(), 50);
    assert!(first.next_cursor.is_some());

    let second = ThreadPageRequest {
        cursor: first.next_cursor,
        ..request
    };
    let second = read_thread_page(&test.db, second).await.unwrap();
    assert_eq!(second.threads.len(), 4);
    assert!(second.next_cursor.is_none());
}

/// Mail that arrived in the same millisecond, in two accounts whose thread ids collide, is where a
/// cursor could skip a conversation or give one twice.
#[tokio::test]
async fn pages_cut_through_equal_times_lose_and_repeat_nothing() {
    let test = TestDb::open();
    let threads = (0..90).flat_map(|index| {
        [ONE, TWO].map(|account| {
            let row = thread(account, format!("t{index:02}"), &["INBOX"]).at(5_000 - index / 60);

            if index % 2 == 0 { row.unread() } else { row }
        })
    });
    test.add_threads(threads).await;

    let mut expected: Vec<(i64, &str, String)> = (0..90)
        .flat_map(|index| {
            [ONE, TWO].map(|account| (-(5_000 - index / 60), account, format!("t{index:02}")))
        })
        .collect();
    expected.sort();

    for unread_only in [false, true] {
        let request = ThreadPageRequest {
            account_ids: accounts(&[ONE, TWO]),
            unread_only,
            ..ThreadPageRequest::default()
        };
        let listed = names(&walk(&test, request).await);
        let expected: Vec<String> = expected
            .iter()
            .filter(|(_, _, id)| !unread_only || id[1..].parse::<u32>().unwrap() % 2 == 0)
            .map(|(_, account, id)| format!("{account}:{id}"))
            .collect();
        assert_eq!(listed, expected);
    }
}
