//! What the store's bulk writes leave in the file. The Electron app opens the same one, so every
//! value must be stored as it stores it.

use kisa_db::rusqlite::types::Value;
use kisa_mail::ids::{LabelId, MailboxRole, MessageId, SystemLabel, ThreadId};
use kisa_mail::store::{
    BodyCandidateQuery, DialectKind, LabelCursorUpdate, LocationChange, MailAddress, MailStore,
    MailboxBatch, MailboxProgress, MailboxRecord, MessageBodies, MessageHeader, MessageLocation,
    MessageMetadata, ThreadChanges,
};
use kisa_store::store::SqliteMailStore;

use crate::support::database::{NOW, TestDb, text};
use crate::support::fake_server::strings;
use crate::support::harness::{ALL_MAIL, account_id, message_id, thread_id};

fn metadata(id: u32) -> MessageMetadata {
    MessageMetadata {
        bcc: Vec::new(),
        cc: Vec::new(),
        first_reference: None,
        from: MailAddress {
            address: format!("{id}@example.com"),
            name: Some(format!("Sender {id}")),
        },
        in_reply_to: None,
        message_id: message_id(&id.to_string()),
        otp_headers: None,
        received_at: i64::from(id) * 1000,
        reply_to: None,
        rfc822_message_id: None,
        sent_at: None,
        size: 100,
        subject: format!("Subject {id}"),
        thread_id: thread_id(&format!("t{id}")),
        to: strings(&["me@example.com"]),
    }
}

/// One All Mail batch: message `id` at UID `id`, read unless named unread.
fn batch(messages: Vec<MessageMetadata>, unread: &[&str]) -> MailboxBatch {
    let locations = messages
        .iter()
        .map(|message| {
            let id = message.message_id.as_str();
            let is_unread = unread.contains(&id);
            let mut label_ids = vec![LabelId::from(SystemLabel::Inbox)];
            label_ids.extend(is_unread.then(|| LabelId::from(SystemLabel::Unread)));

            MessageLocation {
                flags: strings(if is_unread { &[] } else { &["\\Seen"] }),
                label_ids,
                message_id: message.message_id.clone(),
                modseq: None,
                uid: id.parse().expect("a number"),
            }
        })
        .collect();

    MailboxBatch {
        locations,
        messages,
        path: ALL_MAIL.to_owned(),
        progress: MailboxProgress::default(),
        uid_validity: 1,
    }
}

fn plain_body(id: &str, body: &str) -> MessageBodies {
    MessageBodies {
        failed: false,
        headers: Vec::new(),
        headers_truncated: false,
        html: None,
        message_id: message_id(id),
        structure: None,
        text: Some(body.to_owned()),
    }
}

async fn save(store: &SqliteMailStore, batch: MailboxBatch) -> ThreadChanges {
    store
        .apply_mailbox_batch(&account_id(), batch)
        .await
        .expect("the batch is saved")
}

async fn reported(store: &SqliteMailStore, changes: Vec<LocationChange>) -> ThreadChanges {
    store
        .apply_location_changes(&account_id(), ALL_MAIL, changes, MailboxProgress::default())
        .await
        .expect("the changes are saved")
}

fn cache() -> (TestDb, SqliteMailStore) {
    let database = TestDb::open();
    database.insert_account(&account_id(), DialectKind::Gmail);
    let store = database.store();

    (database, store)
}

#[tokio::test]
async fn stores_every_value_as_its_column_holds_it() {
    let (database, store) = cache();
    let subject = "Line one\nline two — 50% off; DROP TABLE mail_messages; --";
    let name = "Ünïcødé \"quoted\" \\ 🙂";
    let mut awkward = metadata(1);
    awkward.cc = strings(&["a@example.com", "b@example.com"]);
    awkward.from.address = "o'brien@example.com".to_owned();
    awkward.from.name = Some(name.to_owned());
    awkward.in_reply_to = Some("<parent@example.com>".to_owned());
    awkward.sent_at = Some(1_700_000_000_123);
    awkward.subject = subject.to_owned();
    let mut batch = batch(vec![awkward], &["1"]);
    batch.locations[0].modseq = Some(u64::MAX);

    save(&store, batch).await;

    assert_eq!(
        database.row(
            "SELECT subject, from_name, from_address, cc_addresses, bcc_addresses, in_reply_to,
               first_reference, headers, sent_at, received_at, size, is_unread, is_starred,
               label_ids, body_state, updated_at
             FROM mail_messages"
        ),
        [
            text(subject),
            text(name),
            text("o'brien@example.com"),
            text(r#"["a@example.com","b@example.com"]"#),
            text("[]"),
            text("<parent@example.com>"),
            Value::Null,
            Value::Null,
            Value::Integer(1_700_000_000_123),
            Value::Integer(1000),
            Value::Integer(100),
            Value::Integer(1),
            Value::Integer(0),
            text(r#"["INBOX","UNREAD"]"#),
            text("none"),
            Value::Integer(NOW),
        ]
    );
    assert_eq!(
        database.row(
            "SELECT flags, label_ids, uid, modseq, uid_validity, updated_at
             FROM mail_message_locations"
        ),
        [
            text("[]"),
            text(r#"["INBOX","UNREAD"]"#),
            Value::Integer(1),
            text("18446744073709551615"),
            text("1"),
            Value::Integer(NOW),
        ]
    );
    assert_eq!(
        database.row(
            "SELECT subject, from_name, attachments, label_ids, is_in_inbox, is_in_trash,
               is_unread, message_count, latest_at, latest_message_id, otp_message_id,
               spam_added_at
             FROM mail_threads"
        ),
        [
            text(subject),
            text(name),
            text("[]"),
            text(r#"["INBOX","UNREAD"]"#),
            Value::Integer(1),
            Value::Integer(0),
            Value::Integer(1),
            Value::Integer(1),
            Value::Integer(1000),
            text("1"),
            Value::Null,
            Value::Null,
        ]
    );
}

// A NUL is possible in a decoded header, and JSON carries it as an escape.
#[tokio::test]
async fn stores_text_a_sender_controls_whole() {
    let (database, store) = cache();
    let subject = "before\0after end";
    let mut message = metadata(1);
    message.from.name = Some(subject.to_owned());
    message.subject = subject.to_owned();

    save(&store, batch(vec![message], &[])).await;

    assert_eq!(
        database.row("SELECT subject, from_name FROM mail_messages"),
        [text(subject), text(subject)]
    );
}

#[tokio::test]
async fn keeps_a_stored_body_when_the_same_message_is_written_again() {
    let (database, store) = cache();
    save(&store, batch(vec![metadata(1)], &[])).await;
    store
        .save_bodies(&account_id(), vec![plain_body("1", "The body")])
        .await
        .expect("the body is saved");
    let mut renamed = metadata(1);
    renamed.subject = "Renamed".to_owned();

    let changes = save(&store, batch(vec![renamed], &[])).await;

    assert_eq!(changes.arrived, Vec::<MessageId>::new());
    assert_eq!(
        database.row("SELECT body_state, body_text, snippet FROM mail_messages"),
        [text("ready"), text("The body"), text("The body")]
    );
    assert_eq!(
        database.row("SELECT snippet, subject FROM mail_threads"),
        [text("The body"), text("Renamed")]
    );
    // The full-text index knows a message by its rowid, and follows its new subject.
    assert_eq!(
        database.row(
            "SELECT count(*) FROM mail_messages_fts f JOIN mail_messages m ON m.rowid = f.rowid
             WHERE mail_messages_fts MATCH 'renamed AND body'"
        ),
        [Value::Integer(1)]
    );
}

#[tokio::test]
async fn ends_a_copy_reported_twice_as_its_last_report_says() {
    let (database, store) = cache();
    save(&store, batch(vec![metadata(1)], &[])).await;
    let first = LocationChange {
        flags: strings(&["\\Flagged"]),
        label_ids: vec![SystemLabel::Inbox.into(), SystemLabel::Unread.into()],
        modseq: None,
        uid: 1,
    };
    let last = LocationChange {
        flags: strings(&["\\Seen", "\\Flagged"]),
        label_ids: vec![SystemLabel::Inbox.into(), SystemLabel::Starred.into()],
        modseq: Some(9),
        uid: 1,
    };

    reported(&store, vec![first, last]).await;

    assert_eq!(
        database.row("SELECT flags, label_ids, modseq FROM mail_message_locations"),
        [
            text(r#"["\\Seen","\\Flagged"]"#),
            text(r#"["INBOX","STARRED"]"#),
            text("9")
        ]
    );
    assert_eq!(
        database.row("SELECT is_unread, is_starred FROM mail_messages"),
        [Value::Integer(0), Value::Integer(1)]
    );
}

#[tokio::test]
async fn records_a_new_mod_sequence_on_a_copy_that_did_not_change() {
    let (database, store) = cache();
    save(&store, batch(vec![metadata(1)], &[])).await;

    let changes = reported(
        &store,
        vec![LocationChange {
            flags: strings(&["\\Seen"]),
            label_ids: vec![SystemLabel::Inbox.into()],
            modseq: Some(12),
            uid: 1,
        }],
    )
    .await;

    assert_eq!(changes, ThreadChanges::default());
    assert_eq!(
        database.row("SELECT modseq FROM mail_message_locations"),
        [text("12")]
    );
}

#[tokio::test]
async fn the_body_queue_passes_over_messages_left_without_a_copy() {
    let (_database, store) = cache();
    save(&store, batch((1..=4).map(metadata).collect(), &[])).await;
    // The two newest lose their only copy; they stay until orphans are collected, and must not
    // stop older mail from being fetched.
    store
        .remove_locations(&account_id(), ALL_MAIL, vec![3, 4])
        .await
        .expect("the copies go");

    let candidates = store
        .body_candidates(
            &account_id(),
            BodyCandidateQuery {
                limit: 2,
                message_ids: None,
                received_after: None,
            },
        )
        .await
        .expect("the queue is read");

    let found: Vec<_> = candidates
        .iter()
        .map(|one| (one.message_id.as_str(), one.mailbox_path.as_str(), one.uid))
        .collect();
    assert_eq!(found, [("2", ALL_MAIL, 2), ("1", ALL_MAIL, 1)]);
}

#[tokio::test]
async fn keeps_the_time_a_conversation_came_to_spam_until_it_leaves() {
    let (database, store) = cache();
    let in_spam = |spam: bool| {
        let mut saved = batch(vec![metadata(1)], &[]);
        let place = if spam {
            SystemLabel::Spam
        } else {
            SystemLabel::Inbox
        };
        saved.locations[0].label_ids = vec![place.into()];
        saved
    };
    let added_at = || database.row("SELECT spam_added_at FROM mail_threads");

    save(&store, in_spam(true)).await;
    assert_eq!(added_at(), [Value::Integer(NOW)]);

    database.execute("UPDATE mail_threads SET spam_added_at = 5");
    save(&store, in_spam(true)).await;
    assert_eq!(added_at(), [Value::Integer(5)]);

    save(&store, in_spam(false)).await;
    assert_eq!(added_at(), [Value::Null]);
}

// A batch moves a message to another conversation when what it answers becomes known.
#[tokio::test]
async fn rebuilds_the_conversation_a_message_leaves() {
    let (database, store) = cache();
    save(&store, batch(vec![metadata(1)], &[])).await;
    let mut moved = metadata(1);
    moved.thread_id = thread_id("elsewhere");

    let changes = save(&store, batch(vec![moved], &[])).await;

    assert_eq!(changes.changed, [thread_id("elsewhere")]);
    assert_eq!(changes.removed, [thread_id("t1")] as [ThreadId; 1]);
    assert_eq!(
        database.row("SELECT thread_id FROM mail_threads"),
        [text("elsewhere")]
    );
}

// Another copy of the message, or the same one read again, brings only the headers a skeleton
// asks for, or none. The ones its body brought decide whether it offers a code.
#[tokio::test]
async fn keeps_the_headers_a_body_brought_when_the_same_message_is_written_again() {
    let (database, store) = cache();
    let code = MessageHeader {
        name: "OTP-Token".to_owned(),
        value: r#""123456"; origin="https://example.com""#.to_owned(),
    };
    save(&store, batch(vec![metadata(1)], &[])).await;
    let mut body = plain_body("1", "The body");
    body.headers = vec![code];
    store
        .save_bodies(&account_id(), vec![body])
        .await
        .expect("the body is saved");
    let headers = || database.row("SELECT headers FROM mail_messages");
    let brought = headers();
    let mut again = metadata(1);
    again.otp_headers = Some(Vec::new());

    save(&store, batch(vec![again], &[])).await;
    assert_eq!(headers(), brought);

    save(&store, batch(vec![metadata(1)], &[])).await;
    assert_eq!(headers(), brought);
    assert_eq!(
        brought,
        [text(
            r#"[{"name":"OTP-Token","value":"\"123456\"; origin=\"https://example.com\""}]"#
        )]
    );
    assert_eq!(
        database.row("SELECT otp_message_id FROM mail_threads"),
        [text("1")]
    );
}

// Kept, a cursor would point into UIDs that no longer mean anything, and the mail above or below
// it would never be read again.
#[tokio::test]
async fn starts_every_walk_of_a_mailbox_over_when_it_is_reset() {
    let (database, store) = cache();
    let record = MailboxRecord {
        delimiter: "/".to_owned(),
        flag_cursor: None,
        highest_modseq: None,
        label_cursor: None,
        message_count: None,
        path: ALL_MAIL.to_owned(),
        role: MailboxRole::All,
        selectable: true,
        skeleton_floor: None,
        synced: true,
        uid_next: None,
        uid_validity: None,
    };
    store
        .replace_mailboxes(&account_id(), vec![record], Vec::new())
        .await
        .expect("the mailbox is saved");
    let mut first = batch(vec![metadata(1)], &[]);
    first.progress = MailboxProgress {
        flag_cursor: Some(40),
        label_cursor: LabelCursorUpdate::Set(30),
        skeleton_floor: Some(1),
        ..MailboxProgress::default()
    };
    save(&store, first).await;

    let progress = MailboxProgress {
        skeleton_floor: Some(90),
        uid_validity: Some(2),
        ..MailboxProgress::default()
    };
    store
        .reset_mailbox(&account_id(), ALL_MAIL, progress)
        .await
        .expect("the mailbox is reset");

    assert_eq!(
        database.row(
            "SELECT flag_cursor, label_cursor, skeleton_floor, uid_validity,
               (SELECT count(*) FROM mail_message_locations)
             FROM mail_mailboxes"
        ),
        [
            Value::Null,
            Value::Null,
            Value::Integer(90),
            text("2"),
            Value::Integer(0)
        ]
    );
}
