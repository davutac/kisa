//! Listing again the mail that builds before the rules in `kisa_mail::listing` filed under Trash
//! or Spam, where nobody saw it. Such rows are in the files of people who used those builds.

use kisa_db::rusqlite::types::Value;
use kisa_mail::ids::ThreadId;
use kisa_mail::mutations::ThreadAction;
use kisa_mail::store::{MailStore, ThreadChanges};

use crate::support::database::text;
use crate::support::fake_server::strings;
use crate::support::harness::{
    ALL_MAIL, Account, account_id, generic_message, generic_reply, gmail_message, thread_id,
    with_flags,
};

async fn relist(account: &Account) -> ThreadChanges {
    account
        .store
        .relist_hidden(&account_id())
        .await
        .expect("conversations are listed again")
}

/// Conversation 400, trashed in Kisa, with nothing arrived since.
async fn trashed_conversation() -> Account {
    let mut account = Account::gmail();
    account
        .server
        .deliver(ALL_MAIL, gmail_message("400", "400"));
    account.sync_fully().await;
    account
        .act(&thread_id("400"), ThreadAction::Trash)
        .await
        .expect("the server takes the action");

    account
}

/// The conversation's row as a list shows it: in the Inbox, in Trash, unread, messages.
fn row(account: &Account) -> Vec<Value> {
    account
        .store
        .database()
        .row("SELECT is_in_inbox, is_in_trash, is_unread, message_count FROM mail_threads")
}

fn listed(in_inbox: i64, in_trash: i64, unread: i64, messages: i64) -> Vec<Value> {
    [in_inbox, in_trash, unread, messages]
        .map(Value::Integer)
        .to_vec()
}

#[tokio::test]
async fn puts_a_conversation_with_mail_outside_trash_back_in_the_inbox() {
    let mut account = trashed_conversation().await;
    account
        .server
        .deliver(ALL_MAIL, with_flags(gmail_message("401", "400"), &[]));
    account.pass().await.expect("the pass ends");
    // The row as it was written before the rule.
    account
        .store
        .database()
        .execute("UPDATE mail_threads SET is_in_trash = 1, message_count = 2");

    assert_eq!(relist(&account).await.changed, [thread_id("400")]);
    assert_eq!(row(&account), listed(1, 0, 1, 1));
    assert_eq!(relist(&account).await, ThreadChanges::default());
}

#[tokio::test]
async fn leaves_a_conversation_that_is_in_trash_altogether_where_it_is() {
    let account = trashed_conversation().await;
    // Gmail leaves the Inbox label on what it moves to Trash.
    let trashed = listed(1, 1, 0, 1);
    assert_eq!(row(&account), trashed);

    assert_eq!(relist(&account).await, ThreadChanges::default());
    assert_eq!(row(&account), trashed);
}

/// The same mail delivered twice, with one copy deleted elsewhere.
async fn twice_delivered() -> (Account, ThreadId) {
    let mut account = Account::icloud_without_condstore();
    account
        .server
        .deliver("INBOX", with_flags(generic_message("twice"), &[]));
    account
        .server
        .deliver("Deleted Messages", generic_message("twice"));
    account.sync_fully().await;
    let (_, thread) = account.ids("twice");

    (account, thread)
}

#[tokio::test]
async fn lists_a_message_again_that_was_filed_by_its_copy_in_trash() {
    let (account, thread) = twice_delivered().await;
    // The rows as they were written when a message carried the labels of every copy.
    account.store.database().execute(
        r#"UPDATE mail_messages SET label_ids = '["INBOX","TRASH"]', is_unread = 0;
           UPDATE mail_threads SET is_in_trash = 1, is_unread = 0;"#,
    );

    assert_eq!(relist(&account).await.changed, [thread]);
    assert_eq!(row(&account), listed(1, 0, 1, 1));
    assert_eq!(relist(&account).await, ThreadChanges::default());
}

#[tokio::test]
async fn lists_a_message_again_beside_mail_that_already_listed_its_conversation() {
    let (mut account, thread) = twice_delivered().await;
    account
        .server
        .deliver("INBOX", generic_reply("answer", "twice"));
    account.pass().await.expect("the pass ends");
    // Under the old rule the answer alone listed the conversation, which was in the Inbox already:
    // no row under Trash leads to this message.
    account.store.database().execute(
        r#"UPDATE mail_messages SET label_ids = '["INBOX","TRASH"]' WHERE subject = 'twice';
           UPDATE mail_threads SET message_count = 1;"#,
    );

    assert_eq!(relist(&account).await.changed, [thread]);
    assert_eq!(row(&account), listed(1, 0, 1, 2));
    assert_eq!(relist(&account).await, ThreadChanges::default());
}

#[tokio::test]
async fn puts_a_reported_conversation_with_mail_in_the_inbox_back_there() {
    let mut account = Account::gmail();
    account
        .server
        .deliver(ALL_MAIL, gmail_message("500", "500"));
    account.sync_fully().await;
    account
        .store
        .database()
        .execute("UPDATE mail_threads SET is_in_inbox = 0, is_in_spam = 1, spam_added_at = 1");

    assert_eq!(relist(&account).await.changed, [thread_id("500")]);
    assert_eq!(
        account
            .store
            .database()
            .row("SELECT is_in_inbox, is_in_spam, spam_added_at, label_ids FROM mail_threads"),
        [
            Value::Integer(1),
            Value::Integer(0),
            Value::Null,
            text(r#"["INBOX"]"#)
        ]
    );
    assert_eq!(strings(&["INBOX"]), account.thread_labels("500"));
}
