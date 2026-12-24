//! Whole conversations.

use std::io::Write;

use flate2::Compression;
use flate2::write::GzEncoder;
use kisa_store::reads::read_conversation;
use serde_json::json;

use crate::support::{Message, ONE, TWO, TestDb, key, message, thread};

fn gzip(html: &str) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(html.as_bytes()).unwrap();
    encoder.finish().unwrap()
}

#[tokio::test]
async fn accounts_with_the_same_ids_open_their_own_conversation() {
    let test = TestDb::open();
    test.add_threads([
        thread(ONE, "t", &["INBOX", "UNREAD", "u:Work"]).unread(),
        thread(TWO, "t", &["INBOX"]),
    ])
    .await;
    test.add_messages([
        Message {
            body_state: "ready",
            body_text: Some("Later"),
            received_at: 2,
            ..message(ONE, "b", "t")
        },
        Message {
            body_html: Some(gzip("<p>First</p>")),
            body_state: "ready",
            body_text: Some("First"),
            labels: vec!["INBOX", "UNREAD"],
            received_at: 1,
            ..message(ONE, "a", "t")
        },
        Message {
            subject: "",
            ..message(TWO, "a", "t")
        },
    ])
    .await;

    let one = read_conversation(&test.db, &key(ONE, "t"))
        .await
        .unwrap()
        .unwrap();
    let ids: Vec<&str> = one
        .thread
        .messages
        .iter()
        .map(|message| message.id.as_str())
        .collect();
    assert_eq!(ids, ["a", "b"]);
    assert_eq!(
        one.thread.messages[0].body.html.as_deref(),
        Some("<p>First</p>")
    );
    assert_eq!(one.thread.messages[1].body.text.as_deref(), Some("Later"));
    assert_eq!(one.thread.labels, ["INBOX", "Work"]);
    assert_eq!(one.thread.places, ["inbox", "label:work"]);
    assert!(one.is_unread && !one.missing_bodies);

    let two = read_conversation(&test.db, &key(TWO, "t"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(two.thread.messages.len(), 1);
    assert_eq!(two.thread.subject, "(No subject)");
    assert!(!two.is_unread && two.missing_bodies);

    let none = read_conversation(&test.db, &key(TWO, "other")).await;
    assert!(none.unwrap().is_none());
}

#[tokio::test]
async fn an_attachment_the_text_may_not_show_is_still_offered() {
    let test = TestDb::open();
    test.add_threads([thread(ONE, "t", &["INBOX"])]).await;
    test.add_messages([Message {
        attachments: json!([
            { "contentId": "logo", "disposition": "inline", "filename": "",
              "mediaType": "image/png", "section": "2", "size": 10 },
            { "disposition": "attachment", "filename": "", "mediaType": "application/pdf",
              "section": "3", "size": 20 },
            { "filename": "../../notes.txt", "mediaType": "text/plain", "section": "4", "size": 3 },
            { "filename": "", "mediaType": "text/calendar", "section": "5", "size": 4 },
        ]),
        ..message(ONE, "m", "t")
    }])
    .await;

    let conversation = read_conversation(&test.db, &key(ONE, "t"))
        .await
        .unwrap()
        .unwrap();
    let offered: Vec<(&str, Option<&str>)> = conversation.thread.messages[0]
        .attachments
        .iter()
        .map(|attachment| (&*attachment.filename, attachment.part_id.as_deref()))
        .collect();

    assert_eq!(offered.len(), 3);
    assert_eq!(offered[0], ("attachment.png", Some("2")));
    assert_eq!(offered[1], ("attachment.pdf", Some("3")));
    assert!(!offered[2].0.contains('/'));
    assert_eq!(conversation.sources[0].attachments.len(), 4);
}
