//! Which message's one-time code a conversation offers, and when it offers none. A wrong answer
//! copies an old code, or one a sender hid from view. Read back through the reader that copies it.

use kisa_contracts::ThreadKey;
use kisa_mail::ids::AccountId;
use kisa_mail::store::{DialectKind, MailStore, MessageBodies, MessageHeader};
use kisa_mail::sync::{body_step, skeleton_step, sync_account};
use kisa_store::reads::read_thread_code;

use crate::support::fake_server::FakeMessage;
use crate::support::harness::{
    ALL_MAIL, Account, account_id, gmail_message, message_id, thread_id,
};

fn token(code: &str) -> String {
    format!(r#""{code}"; origin="https://example.com""#)
}

fn header(name: &str, value: String) -> (String, String) {
    (name.to_owned(), value)
}

/// `id` in the conversation everything here is about, received `at`, with a code in its header.
fn coded(id: &str, at: i64, code: &str) -> FakeMessage {
    let mut message = gmail_message(id, "501");
    message.headers.push(header("OTP-Token", token(code)));
    message.internal_date = at;

    message
}

/// Conversation 501 with one message, whose header names `old-code`.
async fn with_code() -> Account {
    let mut account = Account::gmail();
    account
        .store
        .database()
        .insert_account(&account_id(), DialectKind::Gmail);
    account
        .server
        .deliver(ALL_MAIL, coded("501", 1000, "old-code"));
    account.sync_fully().await;
    account.bodies().await.expect("bodies download");

    account
}

async fn code_in(account: &Account, account_id: AccountId, thread: &str) -> Option<String> {
    let key = ThreadKey {
        account_id,
        thread_id: thread_id(thread),
    };

    read_thread_code(&account.store.database().db, &key)
        .await
        .expect("a read")
        .map(|code| code.expose().to_owned())
}

async fn code(account: &Account) -> Option<String> {
    code_in(account, account_id(), "501").await
}

/// Saves message 501's body again.
async fn replace_body(account: &Account, headers: &[(&str, String)], body: &str) {
    let body = MessageBodies {
        failed: false,
        headers: headers
            .iter()
            .map(|(name, value)| MessageHeader {
                name: (*name).to_owned(),
                value: value.clone(),
            })
            .collect(),
        headers_truncated: false,
        html: None,
        message_id: message_id("501"),
        structure: None,
        text: Some(body.to_owned()),
    };
    account
        .store
        .save_bodies(&account_id(), vec![body])
        .await
        .expect("the body is saved");
}

// The place of a code points into one text. Kept beside another, it would copy whatever stands
// there.
#[tokio::test]
async fn removes_the_old_place_when_a_body_is_replaced_or_deleted() {
    let account = with_code().await;
    let database = account.store.database();
    let places = || database.rows("SELECT offset FROM mail_body_codes");

    replace_body(&account, &[], "Login code: 012345").await;
    assert_eq!(code(&account).await.as_deref(), Some("012345"));
    replace_body(&account, &[], "Your new login code: 543210").await;
    assert_eq!(code(&account).await.as_deref(), Some("543210"));
    replace_body(&account, &[], "Nothing to copy.").await;
    assert_eq!(code(&account).await, None);
    assert!(places().is_empty());

    replace_body(&account, &[], "Login code: 012345").await;
    assert_eq!(places().len(), 1);
    database.execute("DELETE FROM mail_messages WHERE message_id = '501'");
    assert!(places().is_empty());
}

#[tokio::test]
async fn keeps_matching_thread_and_message_ids_of_two_accounts_apart() {
    let mut account = with_code().await;
    let other = AccountId::new("other@example.com").expect("an address");
    let mut scope = account.scope();
    scope.account_id = other.clone();
    sync_account(&mut scope).await.expect("a pass");
    while skeleton_step(&mut scope).await.expect("a step").is_some() {}
    body_step(&mut scope, None).await.expect("bodies download");

    replace_body(&account, &[], "🔑 OTP\n012378").await;

    assert_eq!(code(&account).await.as_deref(), Some("012378"));
    assert_eq!(
        code_in(&account, other, "501").await.as_deref(),
        Some("old-code")
    );
}
