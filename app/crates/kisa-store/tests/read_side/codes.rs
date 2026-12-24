//! One-time codes: copied from the right message, and never shown in a notification.

use kisa_contracts::ThreadPageRequest;
use kisa_db::rusqlite::ToSql;
use kisa_store::reads::{
    NotificationMessage, read_notification_messages, read_thread_code, read_thread_page,
};
use serde_json::json;

use crate::support::{
    Message, ONE, TWO, TestDb, Thread, account, accounts, key, message, message_ids, thread,
};

fn otp_header(code: &str) -> serde_json::Value {
    json!([{ "name": "oTp-ToKeN", "value": format!("\"{code}\"; origin=\"https://example.com\"") }])
}

/// An unread message in the Inbox with its body cached.
fn arrived(account: &'static str, id: &'static str, thread_id: &str) -> Message {
    Message {
        body_state: "ready",
        body_text: Some(""),
        headers: Some(json!([])),
        is_unread: true,
        labels: vec!["INBOX"],
        ..message(account, id, thread_id)
    }
}

async fn mark_code(test: &TestDb, account: &'static str, message_id: &'static str, offset: i64) {
    let params: [Box<dyn ToSql + Send>; 3] =
        [Box::new(account), Box::new(message_id), Box::new(offset)];

    test.execute(
        "INSERT INTO mail_body_codes (account_id, message_id, offset) VALUES (?1, ?2, ?3)",
        params,
    )
    .await;
}

async fn alerts(test: &TestDb, account_id: &str, ids: &[&str]) -> Vec<NotificationMessage> {
    read_notification_messages(&test.db, &account(account_id), &message_ids(ids))
        .await
        .unwrap()
}

/// What an alert says: its message, whether it offers a code, its subject and its snippet.
fn said(alerts: &[NotificationMessage]) -> Vec<(&str, bool, &str, &str)> {
    alerts
        .iter()
        .map(|alert| {
            (
                alert.message_id.as_str(),
                alert.has_one_time_code,
                &*alert.subject,
                &*alert.snippet,
            )
        })
        .collect()
}

#[tokio::test]
async fn accounts_with_the_same_ids_copy_their_own_code() {
    let test = TestDb::open();
    test.add_threads([ONE, TWO].map(|account| Thread {
        otp_message_id: Some("m"),
        ..thread(account, "t", &["INBOX"])
    }))
    .await;
    test.add_messages([
        // In UTF-16 units, as JavaScript counts, the key takes two.
        Message {
            body_text: Some("🔑 OTP 012378"),
            ..arrived(ONE, "m", "t")
        },
        Message {
            headers: Some(otp_header("second")),
            ..arrived(TWO, "m", "t")
        },
    ])
    .await;
    mark_code(&test, ONE, "m", 7).await;
    let code = async |account| {
        read_thread_code(&test.db, &key(account, "t"))
            .await
            .unwrap()
            .map(|code| code.expose().to_owned())
    };

    assert_eq!(code(ONE).await.as_deref(), Some("012378"));
    assert_eq!(code(TWO).await.as_deref(), Some("second"));
    assert_eq!(code("three@example.com").await, None);

    let request = ThreadPageRequest {
        account_ids: accounts(&[ONE, TWO]),
        ..ThreadPageRequest::default()
    };
    let page = read_thread_page(&test.db, request).await.unwrap();
    assert!(page.threads.iter().all(|thread| thread.has_one_time_code));
}

#[tokio::test]
async fn an_alert_never_says_a_code() {
    let test = TestDb::open();
    test.add_threads([
        Thread {
            otp_message_id: Some("header"),
            ..thread(ONE, "codes", &["INBOX"])
        },
        thread(ONE, "conflict", &["INBOX"]),
        thread(ONE, "pending", &["INBOX"]),
        thread(ONE, "order", &["INBOX"]),
    ])
    .await;
    test.add_messages([
        Message {
            headers: Some(otp_header("042817")),
            received_at: 5,
            snippet: "Your code is 042817",
            subject: "Use 042817",
            ..arrived(ONE, "header", "codes")
        },
        // Another message of a conversation with a code hides its snippet, not its subject.
        Message {
            received_at: 4,
            snippet: "Thanks",
            ..arrived(ONE, "reply", "codes")
        },
        // Two numbers, so none is offered, and neither is said.
        Message {
            received_at: 3,
            snippet: "Login code: 654321",
            subject: "Login code: 123456",
            ..arrived(ONE, "conflict", "conflict")
        },
        Message {
            body_state: "none",
            body_text: None,
            received_at: 2,
            snippet: "",
            subject: "123456",
            ..arrived(ONE, "pending", "pending")
        },
        Message {
            received_at: 1,
            snippet: "Order number 456789",
            subject: "Your order number",
            ..arrived(ONE, "order", "order")
        },
    ])
    .await;

    let alerts = alerts(
        &test,
        ONE,
        &["order", "pending", "conflict", "reply", "header"],
    )
    .await;

    assert_eq!(
        said(&alerts),
        [
            ("header", true, "", ""),
            ("reply", false, "Subject", ""),
            ("conflict", false, "", ""),
            ("pending", false, "", ""),
            ("order", false, "Your order number", "Order number 456789"),
        ]
    );
    let needs_body: Vec<bool> = alerts.iter().map(|alert| alert.needs_body).collect();
    assert_eq!(needs_body, [false, false, false, true, false]);
    assert!(!format!("{alerts:?}").contains("456789"));
}

#[tokio::test]
async fn only_unread_inbox_arrivals_of_an_account_that_wants_them_are_announced() {
    let test = TestDb::open();
    test.add_threads([ONE, TWO].map(|account| thread(account, "t", &["INBOX"])))
        .await;
    test.execute(
        "INSERT INTO account_settings (account_email, notifications_enabled, updated_at)
         VALUES ('two@example.com', 0, 0)",
        [],
    )
    .await;
    test.add_messages([
        arrived(ONE, "new", "t"),
        Message {
            is_unread: false,
            ..arrived(ONE, "read", "t")
        },
        Message {
            labels: vec!["u:Archive"],
            ..arrived(ONE, "archived", "t")
        },
        arrived(ONE, "older", "t"),
        arrived(TWO, "new", "t"),
    ])
    .await;
    let ids = ["new", "read", "archived"];

    assert_eq!(
        said(&alerts(&test, ONE, &ids).await),
        [("new", false, "Subject", "")]
    );
    assert!(alerts(&test, TWO, &ids).await.is_empty());
}
