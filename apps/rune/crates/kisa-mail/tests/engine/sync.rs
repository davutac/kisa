//! A mailbox built, followed and rebuilt, and the bodies and attachments read from it.

use std::collections::BTreeMap;
use std::pin::pin;
use std::sync::{Arc, Mutex};

use kisa_mail::attachments::fetch_attachment;
use kisa_mail::ids::Uid;
use kisa_mail::mutations::set_thread_read;
use kisa_mail::session::BodyStructureNode;
use kisa_mail::store::ThreadChanges;
use kisa_mail::sync::{
    Discovery, SyncObserver, SyncScope, load_thread_bodies, merge_thread_changes, skeleton_step,
    sync_account,
};
use kisa_mail::{Fut, MailError};
use tokio::sync::OwnedMutexGuard;

use crate::support::fake_server::{FakeMessage, strings};
use crate::support::harness::{
    ALL_MAIL, Account, SPAM, TRASH, account_id, ending, generic_message, generic_reply,
    gmail_message, label_names, message_id, thread_id, with_flags, with_labels, with_text,
};
use crate::support::memory_store::BodyState;

fn part(section: &str, mime_type: &str, encoding: Option<&str>, size: u64) -> BodyStructureNode {
    BodyStructureNode {
        encoding: encoding.map(ToOwned::to_owned),
        mime_type: mime_type.to_owned(),
        part: Some(section.to_owned()),
        size: Some(size),
        ..BodyStructureNode::default()
    }
}

/// A message with a report attached, whose attachment holds `bytes`.
fn report(id: &str, bytes: &str) -> FakeMessage {
    let alternative = BodyStructureNode {
        child_nodes: vec![
            part("1.1", "text/plain", None, 10),
            part("1.2", "text/html", Some("base64"), 20),
        ],
        mime_type: "multipart/alternative".to_owned(),
        part: Some("1".to_owned()),
        ..BodyStructureNode::default()
    };
    let attachment = BodyStructureNode {
        disposition: Some("attachment".to_owned()),
        disposition_parameters: BTreeMap::from([("filename".to_owned(), "report.pdf".to_owned())]),
        ..part("2", "application/pdf", Some("base64"), 5000)
    };

    FakeMessage {
        sections: BTreeMap::from([
            ("1.2".to_owned(), b"PGk+cmVwb3J0PC9pPg==".to_vec()),
            ("2".to_owned(), bytes.as_bytes().to_vec()),
        ]),
        structure: Some(BodyStructureNode {
            child_nodes: vec![alternative, attachment],
            mime_type: "multipart/mixed".to_owned(),
            ..BodyStructureNode::default()
        }),
        ..gmail_message(id, id)
    }
}

/// A two-message conversation, synced with bodies; returns the first UID.
async fn conversation() -> (Account, Uid) {
    let mut account = Account::gmail();
    let first = account
        .server
        .deliver(ALL_MAIL, with_flags(gmail_message("300", "300"), &[]));
    account
        .server
        .deliver(ALL_MAIL, gmail_message("301", "300"));
    account.sync_fully().await;
    load_thread_bodies(&mut account.scope(), &thread_id("300"))
        .await
        .expect("bodies load");

    (account, first)
}

// ---------------------------------------------------------------- Gmail

#[tokio::test]
async fn builds_the_whole_mailbox_and_threads_by_gmails_ids() {
    let mut account = Account::gmail();
    let server = account.server.clone();
    server.deliver(ALL_MAIL, with_flags(gmail_message("100", "100"), &[]));
    server.skip_uids(ALL_MAIL, 50);
    server.deliver(
        ALL_MAIL,
        with_labels(gmail_message("101", "100"), &["\\Inbox", "\\Sent"]),
    );
    server.deliver(
        ALL_MAIL,
        with_labels(gmail_message("102", "102"), &["Work"]),
    );

    account.sync_fully().await;

    let row = account.thread("100");
    assert!(row.places.is_in_inbox && row.places.is_in_sent && row.is_unread);
    assert_eq!(row.message_count, 2);
    assert!(!account.thread("102").places.is_in_inbox);
    assert_eq!(account.thread_labels("102"), ["u:Work"]);

    let labels = account.store.user_labels(&account_id());
    let labels: Vec<_> = labels.iter().map(|label| label.name.as_str()).collect();
    assert_eq!(labels, ["Work"]);

    let mailboxes = account.store.mailboxes(&account_id());
    let read: Vec<_> = mailboxes
        .iter()
        .filter(|record| record.synced)
        .map(|record| (record.path.as_str(), record.skeleton_floor))
        .collect();
    assert_eq!(
        read,
        [(ALL_MAIL, Some(1)), (SPAM, Some(1)), (TRASH, Some(1))]
    );
}

#[tokio::test]
async fn walks_a_sparse_mailbox_larger_than_one_batch() {
    let mut account = Account::gmail();

    for index in 0..1300 {
        let id = (1000 + index).to_string();
        account.server.deliver(ALL_MAIL, gmail_message(&id, &id));
        account.server.skip_uids(ALL_MAIL, index % 7);
    }

    account.sync_fully().await;

    assert_eq!(account.uids_in(ALL_MAIL).len(), 1300);
}

// A walk cut short saves each batch with the floor it reached, so what follows takes it up there.
#[tokio::test]
async fn a_walk_cut_short_goes_on_from_its_last_batch() {
    let mut account = Account::gmail();

    for index in 0..1200 {
        let id = (1000 + index).to_string();
        account.server.deliver(ALL_MAIL, gmail_message(&id, &id));
    }

    account.pass().await.expect("the pass ends");
    let mut fetches = 0;
    account.server.drop_fetch(move |_, _| {
        fetches += 1;
        fetches == 2
    });
    let cut_short = account.walk().await;
    let cached = account.uids_in(ALL_MAIL);
    account.server.clear_hooks();
    account.server.forget_fetches();
    account.walk().await.expect("the walk ends");

    assert_eq!(ending(&cut_short), "connection");
    assert_eq!(cached, (701..=1200).collect::<Vec<Uid>>());
    assert_eq!(account.uids_in(ALL_MAIL).len(), 1200);
    // The batch that was saved is not read again.
    assert_eq!(account.server.calls_starting("fetch").len(), 3);
}

#[tokio::test]
async fn downloads_the_html_decoded_and_lists_attachments_without_their_bytes() {
    let mut account = Account::gmail();
    account
        .server
        .deliver(ALL_MAIL, gmail_message("200", "200"));
    account.server.deliver(ALL_MAIL, report("201", ""));
    account.sync_fully().await;
    account.bodies().await.expect("bodies download");

    let plain = account.message("200").expect("cached");
    assert_eq!(plain.body, BodyState::Ready);
    assert_eq!(
        plain.html.as_deref(),
        Some("<p>Hello &amp; <b>welcome</b> \u{2713}</p>")
    );

    let reported = account.message("201").expect("cached");
    assert_eq!(reported.html.as_deref(), Some("<i>report</i>"));
    assert_eq!(reported.text, None);
    let attachments = reported.structure.expect("a structure").attachments;
    let [attachment] = attachments.as_slice() else {
        panic!("one attachment is listed");
    };
    assert_eq!(attachment.filename, "report.pdf");
    assert_eq!(attachment.mime_type, "application/pdf");
    assert_eq!((attachment.section.as_str(), attachment.size), ("2", 5000));
    assert!(
        account
            .server
            .fetches()
            .iter()
            .all(|fetch| !fetch.fields.sections.contains(&"2".to_owned()))
    );
    assert_eq!(account.bodies().await, Ok(None));
}

#[tokio::test]
async fn downloads_an_attachment_and_refuses_it_from_a_mailbox_rebuilt_since() {
    let mut account = Account::gmail();
    account.server.deliver(ALL_MAIL, report("210", "Zmlyc3Q="));
    account.server.deliver(ALL_MAIL, report("211", "c2Vjb25k"));
    account.sync_fully().await;
    account.bodies().await.expect("bodies download");
    let id = message_id("210");

    let downloaded = fetch_attachment(&mut account.scope(), &id, "2")
        .await
        .expect("it downloads")
        .expect("it is there");
    // Elsewhere the first mail is deleted and the mailbox is rebuilt, so its UID is the second
    // mail now: the bytes there are another message's.
    account.server.expunge(ALL_MAIL, 1);
    account.server.reset_uid_validity(ALL_MAIL);
    let refused = fetch_attachment(&mut account.scope(), &id, "2").await;

    assert_eq!(downloaded.bytes, b"first");
    assert_eq!(ending(&refused), "mailbox missing");
}

#[tokio::test]
async fn follows_read_state_and_new_mail() {
    let (mut account, first) = conversation().await;
    assert!(account.thread("300").is_unread);

    account.server.set_flags(ALL_MAIL, first, &["\\Seen"]);
    account
        .server
        .deliver(ALL_MAIL, gmail_message("302", "302"));
    let changes = account.pass().await.expect("the pass ends");

    assert!(changes.changed.contains(&thread_id("300")));
    assert!(changes.changed.contains(&thread_id("302")));
    assert!(!account.thread("300").is_unread);
    assert_eq!(account.thread("302").message_count, 1);
}

#[tokio::test]
async fn keeps_a_message_and_its_body_when_gmail_moves_it_to_trash() {
    let (mut account, first) = conversation().await;

    account.server.move_copy(ALL_MAIL, first, TRASH);
    account.pass().await.expect("the pass ends");

    let moved = account.message("300").expect("it stays cached");
    assert_eq!(moved.body, BodyState::Ready);
    assert_eq!(label_names(&moved.label_ids), ["INBOX", "UNREAD", "TRASH"]);
    // The conversation's other message is still in the Inbox, so that is where it is listed, by
    // that message alone.
    let row = account.thread("300");
    assert!(row.places.is_in_inbox && !row.places.is_in_trash);
    assert_eq!(row.message_count, 1);
}

#[tokio::test]
async fn removes_a_message_deleted_for_good_then_its_empty_conversation() {
    let (mut account, first) = conversation().await;
    let trashed = account.server.move_copy(ALL_MAIL, first, TRASH);
    account.pass().await.expect("the pass ends");

    account.server.expunge(TRASH, trashed);
    let removal = account.pass().await.expect("the pass ends");
    assert!(account.message("300").is_none());
    assert_eq!(account.thread("300").message_count, 1);
    assert!(removal.changed.contains(&thread_id("300")));

    account.server.expunge(ALL_MAIL, 2);
    let emptied = account.pass().await.expect("the pass ends");
    assert_eq!(emptied.removed, [thread_id("300")]);
}

#[tokio::test]
async fn marks_a_conversation_read_and_unread_on_the_server_then_in_the_cache() {
    let (mut account, _) = conversation().await;
    let thread = thread_id("300");

    set_thread_read(&mut account.scope(), &thread, true)
        .await
        .expect("it is marked");
    assert!(!account.thread("300").is_unread);
    let stored = format!("store {ALL_MAIL} add \\Seen");
    assert!(account.server.has_call(&stored));

    set_thread_read(&mut account.scope(), &thread, false)
        .await
        .expect("it is marked");
    assert!(account.thread("300").is_unread);
    // The server now has the same flags, so the next sync changes nothing.
    let changes = account.pass().await.expect("the pass ends");
    assert_eq!(changes, ThreadChanges::default());
}

#[tokio::test]
async fn picks_up_label_changes_through_condstore() {
    let mut account = Account::gmail();
    let uid = account
        .server
        .deliver(ALL_MAIL, gmail_message("400", "400"));
    account.sync_fully().await;

    account.server.set_gmail_labels(ALL_MAIL, uid, &["Work"]);
    account.pass().await.expect("the pass ends");

    assert!(!account.thread("400").places.is_in_inbox);
    assert_eq!(account.thread_labels("400"), ["u:Work"]);
}

#[tokio::test]
async fn reports_mail_found_after_the_walk_as_new_never_the_walk_or_a_move() {
    let mut account = Account::gmail();
    let known = account
        .server
        .deliver(ALL_MAIL, with_flags(gmail_message("700", "700"), &[]));
    account.pass().await.expect("the pass ends");
    let walked = skeleton_step(&mut account.scope()).await.expect("a step");

    account
        .server
        .deliver(ALL_MAIL, with_flags(gmail_message("701", "701"), &[]));
    account.server.move_copy(ALL_MAIL, known, TRASH);
    let synced = account.pass().await.expect("the pass ends");

    assert_eq!(
        walked,
        Some(ThreadChanges {
            changed: vec![thread_id("700")],
            ..ThreadChanges::default()
        })
    );
    assert_eq!(synced.arrived, [message_id("701")]);
}

#[tokio::test]
async fn starts_a_mailbox_over_when_uidvalidity_changes_keeping_its_messages() {
    let mut account = Account::gmail();
    account
        .server
        .deliver(ALL_MAIL, gmail_message("500", "500"));
    account.sync_fully().await;
    account.bodies().await.expect("bodies download");

    account.server.reset_uid_validity(ALL_MAIL);
    account.sync_fully().await;

    let message = account.message("500").expect("it stays cached");
    assert_eq!(message.body, BodyState::Ready);
    assert!(account.thread("500").places.is_in_inbox);
}

// ---------------------------------------------------------------- Other servers

#[tokio::test]
async fn treats_copies_in_two_folders_as_one_message_with_both_labels() {
    let mut account = Account::icloud_without_condstore();
    let server = account.server.clone();
    let inbox_uid = server.deliver("INBOX", with_flags(generic_message("x"), &[]));
    server.deliver("Receipts", generic_message("x"));
    server.deliver("Sent Messages", generic_reply("y", "x"));
    account.sync_fully().await;

    let (message, thread) = account.ids("x");
    let labels = |account: &Account| {
        label_names(&account.message(message.as_str()).expect("cached").label_ids)
    };
    assert_eq!(labels(&account), ["INBOX", "UNREAD", "u:Receipts"]);
    let row = account.thread(thread.as_str());
    assert!(row.places.is_in_inbox && row.places.is_in_sent);
    assert_eq!(row.message_count, 2);

    // Another client archives the Inbox copy; without CONDSTORE the count mismatch reveals it, and
    // the message keeps its id.
    server.move_copy("INBOX", inbox_uid, "Archive");
    account.pass().await.expect("the pass ends");

    assert_eq!(labels(&account), ["UNREAD", "u:Receipts"]);
    assert!(!account.thread(thread.as_str()).places.is_in_inbox);
}

#[tokio::test]
async fn downloads_a_body_from_the_messages_own_copy_when_its_folders_number_it_differently() {
    let mut account = Account::icloud_without_condstore();
    // The Inbox's UID 1 is another message, already cached with its body.
    let earlier = with_text(generic_message("earlier"), "earlier body");
    account.server.deliver("INBOX", earlier);
    account.sync_fully().await;
    account.bodies().await.expect("bodies download");

    // One message in two folders: UID 2 in the Inbox, UID 1 in Receipts.
    let copied = with_text(generic_message("copied"), "copied body");
    account.server.deliver("INBOX", copied.clone());
    account.server.deliver("Receipts", copied);
    account.sync_fully().await;
    account.bodies().await.expect("bodies download");

    let message = account.by_subject("copied").expect("cached");
    assert_eq!(message.body, BodyState::Ready);
    assert_eq!(message.text.as_deref(), Some("copied body"));
}

// The server describes the message and answers the fetch of its text with none of it. Saved as
// downloaded, the message would be blank for good.
#[tokio::test]
async fn marks_a_body_failed_when_the_server_returns_none_of_its_parts() {
    let mut account = Account::icloud_without_condstore();
    let mut hollow = with_text(generic_message("hollow"), "0123456789");
    hollow.sections.clear();
    account.server.deliver("INBOX", hollow);
    account.sync_fully().await;

    account.bodies().await.expect("the step ends");

    let message = account.by_subject("hollow").expect("cached");
    assert_eq!(message.body, BodyState::Failed);
}

// A server that cannot serve one part of a message must not cost it the parts it can.
#[tokio::test]
async fn keeps_the_parts_the_server_did_return_when_another_is_missing() {
    let mut account = Account::icloud_without_condstore();
    // The structure describes two parts; the server holds one.
    let halved = FakeMessage {
        structure: Some(BodyStructureNode {
            child_nodes: vec![
                part("1", "text/plain", None, 10),
                part("2", "text/plain", None, 10),
            ],
            mime_type: "multipart/mixed".to_owned(),
            ..BodyStructureNode::default()
        }),
        ..with_text(generic_message("halved"), "first part")
    };
    account.server.deliver("INBOX", halved);
    account.sync_fully().await;

    account.bodies().await.expect("bodies download");

    let message = account.by_subject("halved").expect("cached");
    assert_eq!(message.body, BodyState::Ready);
    assert_eq!(message.text.as_deref(), Some("first part"));
}

// Opening the conversation tries it again; the background queue moves on, so older bodies behind
// it still download.
#[tokio::test]
async fn marks_a_body_failed_when_the_server_will_not_return_its_text() {
    let mut account = Account::icloud_without_condstore();
    let older = with_text(generic_message("older"), "older body");
    account.server.deliver("INBOX", older);
    account.server.deliver(
        "INBOX",
        FakeMessage {
            internal_date: 1_700_000_100_000,
            withholds_sections: true,
            ..with_text(generic_message("stuck"), "never sent")
        },
    );
    account.sync_fully().await;

    account.bodies().await.expect("the step ends");

    let state = |subject: &str| account.by_subject(subject).expect("cached").body;
    assert_eq!(state("older"), BodyState::Ready);
    assert_eq!(state("stuck"), BodyState::Failed);
    assert_eq!(account.bodies().await, Ok(None));
}

/// Marked failed, its text would stay out of search until someone opened the conversation.
#[tokio::test]
async fn downloads_a_body_from_where_the_message_was_moved_while_it_was_being_read() {
    let mut account = Account::icloud();
    let server = account.server.clone();
    let uid = server.deliver("INBOX", with_text(generic_message("x"), "one"));
    server.deliver("INBOX", with_text(generic_message("y"), "two"));
    account.sync_fully().await;
    let mut reads = 0;
    server.on_read(move |server, _| {
        reads += 1;

        // Between the fetch of its structure and that of its text.
        if reads == 2 {
            server.move_copy("INBOX", uid, "Receipts");
        }
    });

    account.bodies().await.expect("bodies download");
    let (id, _) = account.ids("x");
    let body = |account: &Account| account.message(id.as_str()).expect("cached").body;
    assert_eq!(body(&account), BodyState::None);

    account.pass().await.expect("the pass ends");
    account.bodies().await.expect("bodies download");
    assert_eq!(body(&account), BodyState::Ready);
}

#[tokio::test]
async fn reports_nothing_to_do_when_no_pending_body_could_be_downloaded() {
    let mut account = Account::icloud_without_condstore();
    let gone = with_text(generic_message("gone"), "gone");
    let uid = account.server.deliver("INBOX", gone);
    account.sync_fully().await;
    // Deleted elsewhere before its body was fetched; the next sync removes it.
    account.server.expunge("INBOX", uid);

    assert_eq!(account.bodies().await, Ok(None));
}

// Two accounts may hold the same mail under the same ids, and share one cache.
#[tokio::test]
async fn work_for_one_account_leaves_anothers_copy_of_the_same_mail_alone() {
    let mut account = Account::gmail();
    account
        .server
        .deliver(ALL_MAIL, gmail_message("900", "900"));
    account.sync_fully().await;
    let other = kisa_mail::ids::AccountId::new("other@example.com").expect("an address");
    let mut scope = account.scope();
    scope.account_id = other.clone();
    sync_account(&mut scope).await.expect("a pass");
    skeleton_step(&mut scope).await.expect("a step");
    let before = account.store.copies(&other);

    account.server.set_flags(ALL_MAIL, 1, &[]);
    account.pass().await.expect("the pass ends");

    assert_eq!(before.len(), 1);
    assert_eq!(account.store.copies(&other), before);
    assert_eq!(before[0].location.flags, strings(&["\\Seen"]));
    assert!(account.thread("900").is_unread);
}

/// Work that takes the cache's turn between two steps of a pass, as the user's own action may.
struct TakesTurnAfterDiscovery {
    lock: Arc<tokio::sync::Mutex<()>>,
    turn: Mutex<Option<OwnedMutexGuard<()>>>,
}

impl SyncObserver for TakesTurnAfterDiscovery {
    fn discovered<'s>(&'s self, _discovery: &'s Discovery) -> Fut<'s, ()> {
        let turn = Arc::clone(&self.lock).try_lock_owned();
        *self.turn.lock().expect("no panic holds it") =
            Some(turn.expect("a pass holds no turn between its steps"));

        Box::pin(std::future::ready(()))
    }

    fn refreshed<'s>(
        &'s self,
        _scope: &'s mut SyncScope<'_>,
        _changes: ThreadChanges,
    ) -> Fut<'s, Result<(), MailError>> {
        panic!("a pass is no wait")
    }

    fn salvaged(&self, _saved: ThreadChanges) -> Fut<'_, ()> {
        panic!("the pass does not fail")
    }
}

// A pass and the user's own action write the same copies. The action holds the lock around its
// whole work, and a pass that wrote in between would put back what the action is changing.
#[tokio::test]
async fn a_pass_touches_nothing_while_other_work_holds_the_accounts_cache() {
    let mut account = Account::gmail();
    account
        .server
        .deliver(ALL_MAIL, gmail_message("900", "900"));
    account.sync_fully().await;
    account.server.set_flags(ALL_MAIL, 1, &[]);
    let (server, store) = (account.server.clone(), Arc::clone(&account.store));
    let is_unread = || {
        store
            .thread(&account_id(), "900")
            .is_some_and(|row| row.is_unread)
    };
    let lock = Arc::new(tokio::sync::Mutex::new(()));
    let between = TakesTurnAfterDiscovery {
        lock: Arc::clone(&lock),
        turn: Mutex::default(),
    };
    let turn = lock.lock().await;
    let mut scope = account.scope();
    scope.cache_lock = Some(&lock);
    scope.observer = Some(&between);
    let mut pass = pin!(sync_account(&mut scope));

    // Polled far more often than the fake's commands yield, so only the lock can be holding it.
    for _ in 0..200 {
        assert!(futures::poll!(&mut pass).is_pending());
    }
    assert!(between.turn.lock().expect("no panic holds it").is_none());

    drop(turn);
    let statuses = server.statuses();
    for _ in 0..200 {
        assert!(futures::poll!(&mut pass).is_pending());
    }
    let taken = between.turn.lock().expect("no panic holds it").take();
    assert!(taken.is_some());
    assert_eq!(server.statuses(), statuses);
    assert!(!is_unread());

    drop(taken);
    pass.await.expect("the pass ends");
    assert!(is_unread());
}

// A window told that a conversation changed reads it again, and would keep one that is gone.
#[test]
fn a_conversation_one_step_removed_is_not_also_reported_as_changed() {
    let changed = ThreadChanges {
        changed: vec![thread_id("gone"), thread_id("kept")],
        ..ThreadChanges::default()
    };
    let removed = ThreadChanges {
        removed: vec![thread_id("gone")],
        ..ThreadChanges::default()
    };

    let merged = merge_thread_changes([changed, removed]);

    assert_eq!(merged.changed, [thread_id("kept")]);
    assert_eq!(merged.removed, [thread_id("gone")]);
}
