//! Labels made, renamed and deleted, in Kisa and in another client.

use kisa_mail::ids::{Uid, user_label_id};
use kisa_mail::labels::{create_label, delete_label, rename_label};
use kisa_mail::mutations::ThreadAction;
use kisa_mail::store::ThreadChanges;
use kisa_mail::sync::relabel_step;

use crate::support::harness::{
    ALL_MAIL, Account, Recorder, account_id, ending, generic_message, gmail_message, thread_id,
    with_labels,
};

fn user_labels(account: &Account) -> Vec<String> {
    let mut labels: Vec<String> = account
        .store
        .user_labels(&account_id())
        .into_iter()
        .map(|label| label.id.into())
        .collect();
    labels.sort();
    labels
}

/// A full pass, and whether its discovery changed the labels.
async fn labels_changed_by_pass(account: &mut Account) -> bool {
    let recorder = Recorder::default();
    account.pass_with(&recorder).await.expect("the pass ends");
    let discoveries = recorder.discoveries();
    let [discovery] = discoveries.as_slice() else {
        panic!("a pass reports its discovery once");
    };

    discovery.labels_changed
}

fn all_mail_cursor(at: Uid) -> Vec<(String, Uid)> {
    vec![(ALL_MAIL.to_owned(), at)]
}

/// Conversation 800, in the Inbox and labelled Work and Work/Sub.
async fn gmail_work_message() -> Account {
    let mut account = Account::gmail();
    account.server.add_mailbox("Work/Sub");
    let labels = &["\\Inbox", "Work", "Work/Sub"];
    let message = with_labels(gmail_message("800", "800"), labels);
    account.server.deliver(ALL_MAIL, message);
    account.sync_fully().await;

    account
}

async fn icloud_receipt() -> Account {
    let mut account = Account::icloud_without_condstore();
    account.server.deliver("INBOX", generic_message("inbox"));
    account
        .server
        .deliver("Receipts", generic_message("receipt"));
    account.sync_fully().await;

    account
}

// ---------------------------------------------------------------- Gmail

#[tokio::test]
async fn creates_a_nested_label_that_takes_conversations_at_once() {
    let mut account = gmail_work_message().await;

    let created = create_label(&mut account.scope(), " Projects / Kisa ")
        .await
        .expect("it is created");
    let file = ThreadAction::SetLabel {
        label_id: created.label.id.clone(),
        applied: true,
    };
    account
        .act(&thread_id("800"), file)
        .await
        .expect("it is filed");

    assert_eq!(created.label.id, user_label_id("Projects/Kisa"));
    assert_eq!(created.label.name, "Projects/Kisa");
    assert!(account.server.has_call("create Projects/Kisa"));
    let labels = account.thread_labels("800");
    assert!(labels.contains(&"u:Projects/Kisa".to_owned()));
}

#[tokio::test]
async fn renames_a_label_and_those_under_it_keeping_conversations() {
    let mut account = gmail_work_message().await;

    rename_label(&mut account.scope(), &user_label_id("Work"), "Office")
        .await
        .expect("it is renamed");

    let labels = ["INBOX", "u:Office", "u:Office/Sub"];
    assert_eq!(account.thread_labels("800"), labels);
    assert_eq!(user_labels(&account), ["u:Office", "u:Office/Sub"]);
    // Gmail relabels without a new mod-sequence; the cache already agrees.
    assert_eq!(account.pass().await, Ok(ThreadChanges::default()));
}

#[tokio::test]
async fn deletes_a_label_and_takes_it_off_its_conversations() {
    let mut account = gmail_work_message().await;

    delete_label(&mut account.scope(), &user_label_id("Work"))
        .await
        .expect("it is deleted");

    assert_eq!(account.thread_labels("800"), ["INBOX", "u:Work/Sub"]);
    assert_eq!(user_labels(&account), ["u:Work/Sub"]);
}

#[tokio::test]
async fn reads_labels_again_after_a_label_is_renamed_on_the_web() {
    let mut account = gmail_work_message().await;
    account
        .server
        .deliver(ALL_MAIL, gmail_message("801", "801"));
    account.pass().await.expect("the pass ends");

    account.server.rename_mailbox("Work", "Office");
    assert!(labels_changed_by_pass(&mut account).await);
    // The old names come off at once; the new ones need the reread.
    assert_eq!(account.thread_labels("800"), ["INBOX"]);
    assert_eq!(account.label_cursors(), all_mail_cursor(3));

    let first = relabel_step(&mut account.scope()).await;
    let more = account.relabel_fully().await;

    // Only the conversation whose labels differ is written.
    assert_eq!(
        first,
        Ok(Some(ThreadChanges {
            changed: vec![thread_id("800")],
            ..ThreadChanges::default()
        }))
    );
    assert_eq!(more, Ok(1));
    let labels = ["INBOX", "u:Office", "u:Office/Sub"];
    assert_eq!(account.thread_labels("800"), labels);
    assert!(account.label_cursors().is_empty());
}

#[tokio::test]
async fn takes_a_label_deleted_on_the_web_off_without_reading_labels_again() {
    let mut account = gmail_work_message().await;

    account.server.remove_mailbox("Work");

    assert!(labels_changed_by_pass(&mut account).await);
    assert_eq!(account.thread_labels("800"), ["INBOX", "u:Work/Sub"]);
    assert_eq!(relabel_step(&mut account.scope()).await, Ok(None));
}

#[tokio::test]
async fn reads_labels_again_after_a_rename_in_kisa_and_caches_them_as_the_server_has_them() {
    let mut account = gmail_work_message().await;

    rename_label(&mut account.scope(), &user_label_id("Work"), "Office")
        .await
        .expect("it is renamed");
    assert_eq!(account.label_cursors(), all_mail_cursor(2));
    // What the server made of the rename differs from the rule the cache was moved by.
    account
        .server
        .set_gmail_labels(ALL_MAIL, 1, &["\\Inbox", "Office"]);

    // One step reads the copies, and one finds none left.
    assert_eq!(account.relabel_fully().await, Ok(2));
    assert_eq!(account.thread_labels("800"), ["INBOX", "u:Office"]);
    assert!(account.label_cursors().is_empty());
}

#[tokio::test]
async fn reads_no_labels_again_for_an_unchanged_list_or_a_new_label() {
    let mut account = gmail_work_message().await;

    assert!(!labels_changed_by_pass(&mut account).await);
    create_label(&mut account.scope(), "Travel")
        .await
        .expect("it is created");
    account.server.add_mailbox("Receipts");

    assert!(labels_changed_by_pass(&mut account).await);
    assert!(account.label_cursors().is_empty());
}

#[tokio::test]
async fn resumes_a_label_reread_that_failed_and_starts_it_over_after_another_rename() {
    let mut account = gmail_work_message().await;
    account.server.rename_mailbox("Work", "Office");
    account.pass().await.expect("the pass ends");

    account.server.drop_fetch(|_, _| true);
    let failed = relabel_step(&mut account.scope()).await;
    account.server.clear_hooks();
    assert_eq!(ending(&failed), "connection");
    assert_eq!(account.label_cursors(), all_mail_cursor(2));

    relabel_step(&mut account.scope()).await.expect("a step");
    assert_eq!(account.label_cursors(), all_mail_cursor(1));

    account.server.rename_mailbox("Office", "Desk");
    account.pass().await.expect("the pass ends");
    assert_eq!(account.label_cursors(), all_mail_cursor(2));

    account.relabel_fully().await.expect("the reread ends");
    let labels = ["INBOX", "u:Desk", "u:Desk/Sub"];
    assert_eq!(account.thread_labels("800"), labels);
}

#[tokio::test]
async fn refuses_names_gmail_or_the_mailbox_list_would_misread() {
    let mut account = gmail_work_message().await;

    for name in ["Inbox", "work", "a//b", "[Gmail]/x"] {
        let refused = create_label(&mut account.scope(), name).await;
        assert_eq!(ending(&refused), "protocol", "{name}");
    }

    assert!(account.server.calls_starting("create").is_empty());
}

// ---------------------------------------------------------------- Other servers

#[tokio::test]
async fn reports_folders_another_client_added_or_deleted() {
    let mut account = icloud_receipt().await;

    assert!(!labels_changed_by_pass(&mut account).await);
    account.server.remove_mailbox("Receipts");
    assert!(labels_changed_by_pass(&mut account).await);
    assert!(user_labels(&account).is_empty());
    account.server.add_mailbox("Travel");
    assert!(labels_changed_by_pass(&mut account).await);
    account.server.rename_mailbox("Travel", "Trips");
    account.pass().await.expect("the pass ends");

    assert_eq!(user_labels(&account), ["u:Trips"]);
    // Folders are read as mailboxes, so a rename needs no label reread.
    assert!(account.label_cursors().is_empty());
}

#[tokio::test]
async fn reports_a_deleted_folder_even_when_the_rest_of_the_pass_fails() {
    let mut account = icloud_receipt().await;
    let (_, thread) = account.ids("receipt");
    account.server.remove_mailbox("Receipts");
    account.server.deliver("INBOX", generic_message("later"));
    account.server.drop_fetch(|_, _| true);
    let recorder = Recorder::default();

    let ended = account.pass_with(&recorder).await;

    assert_eq!(ending(&ended), "connection");
    let discoveries = recorder.discoveries();
    let [discovery] = discoveries.as_slice() else {
        panic!("the discovery is reported once");
    };
    assert!(discovery.labels_changed);
    assert_eq!(discovery.changes.changed, [thread]);
}

#[tokio::test]
async fn creates_a_folder_that_takes_mail_at_once() {
    let mut account = icloud_receipt().await;
    let (message, thread) = account.ids("inbox");

    let created = create_label(&mut account.scope(), "Travel")
        .await
        .expect("it is created");
    let file = ThreadAction::SetLabel {
        label_id: created.label.id,
        applied: true,
    };
    account.act(&thread, file).await.expect("it is filed");

    assert_eq!(account.paths_of(&message), ["INBOX", "Travel"]);
    let labels = account.thread_labels(thread.as_str());
    assert!(labels.contains(&"u:Travel".to_owned()));
}

#[tokio::test]
async fn renames_a_folder_without_walking_it_again() {
    let mut account = icloud_receipt().await;
    let (message, thread) = account.ids("receipt");

    rename_label(&mut account.scope(), &user_label_id("Receipts"), "Bills")
        .await
        .expect("it is renamed");
    let changes = account.pass().await;

    assert_eq!(account.paths_of(&message), ["Bills"]);
    assert_eq!(account.thread_labels(thread.as_str()), ["u:Bills"]);
    assert_eq!(changes, Ok(ThreadChanges::default()));
    // Only flags may be read again; no message is fetched anew.
    assert!(
        !account
            .server
            .fetches()
            .iter()
            .any(|fetch| fetch.path == "Bills" && fetch.fields.envelope)
    );
}

#[tokio::test]
async fn reads_a_renamed_folder_where_it_is_now_with_mail_that_reached_it_meanwhile() {
    let mut account = icloud_receipt().await;
    account.server.deliver("Receipts", generic_message("late"));

    rename_label(&mut account.scope(), &user_label_id("Receipts"), "Bills")
        .await
        .expect("it is renamed");

    assert_eq!(account.paths_of(&account.ids("late").0), ["Bills"]);
}

#[tokio::test]
async fn moves_a_folders_mail_to_archive_before_deleting_it() {
    let mut account = icloud_receipt().await;
    let (message, thread) = account.ids("receipt");

    delete_label(&mut account.scope(), &user_label_id("Receipts"))
        .await
        .expect("it is deleted");

    let calls = account.server.calls();
    let place = |wanted: &str| calls.iter().position(|call| call == wanted);
    let moved = place("move Receipts -> Archive").expect("its mail is moved");
    assert!(moved < place("delete Receipts").expect("it is deleted"));
    assert_eq!(account.paths_of(&message), ["Archive"]);
    assert!(account.thread_labels(thread.as_str()).is_empty());
    assert!(user_labels(&account).is_empty());
}
