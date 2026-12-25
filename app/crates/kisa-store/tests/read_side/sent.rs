//! The user's own sent mail, which a model may learn from.

use kisa_store::reads::{count_sent_messages, read_sent_messages};

use crate::support::{Message, ONE, TWO, TestDb, account, message, thread};

fn mail(owner: &'static str, id: &'static str, labels: &[&'static str], at: i64) -> Message {
    Message {
        body_state: "ready",
        body_text: Some(id),
        labels: labels.to_vec(),
        received_at: at,
        ..message(owner, id, "t")
    }
}

/// Mail others wrote, drafts nobody sent and mail in Trash are nobody's writing to learn from.
#[tokio::test]
async fn only_what_the_account_sent_is_read_newest_first() {
    let test = TestDb::open();
    for owner in [ONE, TWO] {
        test.add_account(owner).await;
    }
    test.add_threads([
        thread(ONE, "t", &["INBOX", "SENT"]).at(9),
        thread(ONE, "trashed", &["SENT", "TRASH"]).at(8),
        thread(TWO, "t", &["SENT"]).at(7),
    ])
    .await;
    test.add_messages([
        mail(ONE, "older", &["SENT"], 1),
        mail(ONE, "received", &["INBOX"], 2),
        mail(ONE, "newer", &["INBOX", "SENT"], 3),
        mail(ONE, "draft", &["SENT"], 4),
        mail(ONE, "deleted-alone", &["SENT", "TRASH"], 8),
        mail(ONE, "spam-alone", &["SENT", "SPAM"], 9),
        Message {
            thread_id: "trashed".into(),
            ..mail(ONE, "trashed", &["SENT", "TRASH"], 5)
        },
        Message {
            body_state: "none",
            body_text: None,
            ..mail(ONE, "not-loaded", &["SENT"], 6)
        },
        mail(TWO, "other", &["SENT"], 7),
    ])
    .await;
    test.execute(
        "UPDATE mail_messages SET is_draft = 1 WHERE message_id = 'draft'",
        [],
    )
    .await;

    let sent = read_sent_messages(&test.db, &account(ONE), 10)
        .await
        .unwrap();
    let texts: Vec<_> = sent
        .iter()
        .map(|it| it.body_text.as_deref().unwrap())
        .collect();
    assert_eq!(texts, ["newer", "older"]);
    assert!(sent.iter().all(|it| it.account_id == account(ONE)));
    assert_eq!(
        read_sent_messages(&test.db, &account(ONE), 1)
            .await
            .unwrap(),
        sent[..1]
    );

    let counts = count_sent_messages(&test.db, 10).await.unwrap();
    assert_eq!(counts, [(account(ONE), 2), (account(TWO), 1)]);
    let counts = count_sent_messages(&test.db, 1).await.unwrap();
    assert_eq!(counts, [(account(ONE), 1), (account(TWO), 1)]);
}
