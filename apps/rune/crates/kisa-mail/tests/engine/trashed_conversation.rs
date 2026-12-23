//! A conversation with one message in Trash and another outside it: mail that arrived after the
//! conversation was trashed. Gmail lists it in the Inbox by the new message, and so must Kisa, or
//! the mail is never seen.

use kisa_mail::ids::{MessageId, ThreadId, user_label_id};
use kisa_mail::mutations::ThreadAction;

use crate::support::harness::{
    ALL_MAIL, Account, generic_message, generic_reply, gmail_message, label_names, thread_id,
    with_flags,
};

async fn act(account: &mut Account, thread: &ThreadId, action: ThreadAction) {
    account
        .act(thread, action)
        .await
        .expect("the server takes the action");
}

/// Conversation 400, trashed in Kisa, that an unread message then arrived in.
async fn trashed_then_answered() -> Account {
    let mut account = Account::gmail();
    account
        .server
        .deliver(ALL_MAIL, gmail_message("400", "400"));
    account.sync_fully().await;
    act(&mut account, &thread_id("400"), ThreadAction::Trash).await;
    let answer = with_flags(gmail_message("401", "400"), &[]);
    account.server.deliver(ALL_MAIL, answer);
    account.pass().await.expect("the pass ends");

    account
}

#[tokio::test]
async fn is_listed_in_the_inbox_by_the_mail_outside_trash() {
    let account = trashed_then_answered().await;

    let row = account.thread("400");
    assert!(row.places.is_in_inbox && !row.places.is_in_trash && row.is_unread);
    assert_eq!(row.message_count, 1);
    let labels = account.thread_labels("400");
    assert!(!labels.contains(&"TRASH".to_owned()));
}

#[tokio::test]
async fn is_filed_under_trash_with_all_of_it_once_the_rest_is_trashed_too() {
    let mut account = trashed_then_answered().await;

    act(&mut account, &thread_id("400"), ThreadAction::Trash).await;

    let row = account.thread("400");
    assert!(row.places.is_in_trash);
    assert_eq!(row.message_count, 2);
}

// Undo of the first Trash, pressed after the new mail arrived.
#[tokio::test]
async fn gets_the_trashed_message_back_when_it_is_restored() {
    let mut account = trashed_then_answered().await;

    act(&mut account, &thread_id("400"), ThreadAction::MoveToInbox).await;

    let message = account.message("400").expect("cached");
    assert!(!label_names(&message.label_ids).contains(&"TRASH".to_owned()));
    assert_eq!(account.thread("400").message_count, 2);
}

#[tokio::test]
async fn a_reported_conversation_is_listed_by_new_inbox_mail_and_under_spam_without_it() {
    let mut account = Account::gmail();
    account
        .server
        .deliver(ALL_MAIL, gmail_message("500", "500"));
    account.sync_fully().await;
    let thread = thread_id("500");
    act(&mut account, &thread, ThreadAction::MoveToSpam).await;
    assert!(account.thread("500").places.is_in_spam);

    let answer = with_flags(gmail_message("501", "500"), &[]);
    account.server.deliver(ALL_MAIL, answer);
    account.pass().await.expect("the pass ends");
    let row = account.thread("500");
    assert!(row.places.is_in_inbox && !row.places.is_in_spam);
    assert_eq!(row.message_count, 1);

    act(&mut account, &thread, ThreadAction::MoveToSpam).await;
    let row = account.thread("500");
    assert!(row.places.is_in_spam);
    assert_eq!(row.message_count, 2);
}

// A label is a folder outside Gmail, and labelling copies a message into it. Copying the trashed
// message would bring it back.
#[tokio::test]
async fn labelling_files_the_message_outside_trash_and_leaves_the_trashed_one() {
    let mut account = Account::icloud_without_condstore();
    account.server.deliver("INBOX", generic_message("first"));
    account.sync_fully().await;
    let (_, thread) = account.ids("first");
    act(&mut account, &thread, ThreadAction::Trash).await;
    let reply = generic_reply("reply", "first");
    account.server.deliver("INBOX", reply);
    account.pass().await.expect("the pass ends");

    let file = ThreadAction::SetLabel {
        label_id: user_label_id("Receipts"),
        applied: true,
    };
    act(&mut account, &thread, file).await;

    let copies = account.server.calls_starting("copy");
    assert_eq!(copies, ["copy INBOX -> Receipts"]);
    let row = account.thread(thread.as_str());
    assert!(row.places.is_in_inbox && !row.places.is_in_trash);
    assert_eq!(row.message_count, 1);
}

/// The same mail delivered twice, with one copy deleted elsewhere.
async fn twice_delivered(discarded: &str) -> (Account, MessageId, ThreadId) {
    let mut account = Account::icloud_without_condstore();
    let unread = with_flags(generic_message("twice"), &[]);
    account.server.deliver("INBOX", unread);
    account.server.deliver(discarded, generic_message("twice"));
    account.sync_fully().await;
    let (message, thread) = account.ids("twice");

    (account, message, thread)
}

// One Message-ID in two mailboxes is one message with two copies. A copy in Trash must not file
// the copy in the Inbox there with it.
#[tokio::test]
async fn a_message_with_a_discarded_copy_is_listed_by_its_copy_in_the_inbox() {
    for discarded in ["Deleted Messages", "Junk"] {
        let (account, message, thread) = twice_delivered(discarded).await;

        let row = account.thread(thread.as_str());
        assert!(row.places.is_in_inbox && row.is_unread, "{discarded}");
        assert!(!row.places.is_in_spam && !row.places.is_in_trash);
        assert_eq!(row.message_count, 1);
        let message = account.message(message.as_str()).expect("cached");
        assert_eq!(label_names(&message.label_ids), ["INBOX", "UNREAD"]);
    }
}

#[tokio::test]
async fn is_filed_under_trash_once_its_inbox_copy_is_trashed_too() {
    let (mut account, _, thread) = twice_delivered("Deleted Messages").await;

    act(&mut account, &thread, ThreadAction::Trash).await;

    let places = account.thread(thread.as_str()).places;
    assert!(places.is_in_trash && !places.is_in_inbox);
}
