//! Which message's one-time code a conversation offers, and when it offers none. A wrong answer
//! copies an old code, or one a sender hid from view. Read back through the reader that copies it.

use std::collections::BTreeMap;

use kisa_contracts::ThreadKey;
use kisa_mail::ids::AccountId;
use kisa_mail::store::{DialectKind, MailStore, MessageBodies, MessageHeader};
use kisa_mail::sync::{body_step, skeleton_step, sync_account};
use kisa_store::reads::read_thread_code;

use crate::support::database::text;
use crate::support::fake_server::FakeMessage;
use crate::support::harness::{
    ALL_MAIL, Account, TRASH, account_id, generic_message, generic_reply, gmail_message,
    message_id, thread_id, with_labels, with_text,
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

fn html(message: FakeMessage, html: &str) -> FakeMessage {
    FakeMessage {
        sections: BTreeMap::from([("1".to_owned(), html.as_bytes().to_vec())]),
        ..message
    }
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

#[tokio::test]
async fn takes_the_newest_code_by_when_mail_was_received_before_its_body_is_downloaded() {
    let mut account = with_code().await;
    assert_eq!(code(&account).await.as_deref(), Some("old-code"));

    account
        .server
        .deliver(ALL_MAIL, coded("502", 3000, "00A-1b"));
    account
        .server
        .deliver(ALL_MAIL, coded("503", 2000, "middle-code"));
    account.sync_fully().await;

    assert_eq!(
        account
            .store
            .database()
            .row("SELECT body_state FROM mail_messages WHERE message_id = '502'"),
        [text("none")]
    );
    assert_eq!(code(&account).await.as_deref(), Some("00A-1b"));
    account.bodies().await.expect("bodies download");
    assert_eq!(code(&account).await.as_deref(), Some("00A-1b"));
}

#[tokio::test]
async fn withholds_the_previous_code_only_until_a_newer_reply_is_checked() {
    let mut account = with_code().await;
    account
        .server
        .deliver(ALL_MAIL, gmail_message("504", "501"));
    account.sync_fully().await;
    assert_eq!(code(&account).await, None);

    account.bodies().await.expect("bodies download");
    assert_eq!(code(&account).await.as_deref(), Some("old-code"));
}

#[tokio::test]
async fn replaces_an_older_header_code_with_a_newer_body_code() {
    let mut account = with_code().await;
    let newer = html(
        gmail_message("502", "501"),
        "<p>Your sign-in code is 006173.</p>",
    );
    account.server.deliver(ALL_MAIL, newer);
    account.sync_fully().await;
    assert_eq!(code(&account).await, None);

    account.bodies().await.expect("bodies download");
    assert_eq!(code(&account).await.as_deref(), Some("006173"));
}

#[tokio::test]
async fn prefers_an_explicit_header_and_never_guesses_on_malformed_fields_or_list_mail() {
    let account = with_code().await;
    let body = "Your verification code is\n006173\nKeep this number private.";

    replace_body(&account, &[("OTP-Token", token("00A-1b"))], body).await;
    assert_eq!(code(&account).await.as_deref(), Some("00A-1b"));

    for refused in [
        [("OTP-Token", "invalid".to_owned())],
        [("List-Unsubscribe", "<https://example.com>".to_owned())],
        [("list-id", "<news.example.com>".to_owned())],
    ] {
        replace_body(&account, &refused, body).await;
        assert_eq!(code(&account).await, None, "{refused:?}");
    }

    replace_body(&account, &[], body).await;
    assert_eq!(code(&account).await.as_deref(), Some("006173"));
}

#[tokio::test]
async fn does_not_guess_from_the_body_when_the_header_limit_hides_a_duplicate() {
    let mut account = with_code().await;
    let mut message = html(
        gmail_message("502", "502"),
        "<p>Verification code</p><h2>006173</h2>",
    );
    message.headers.push(header("OTP-Token", token("first")));
    message
        .headers
        .extend((0..999).map(|_| header("References", "<x@example.com>".to_owned())));
    message.headers.push(header("OTP-Token", token("second")));
    account.server.deliver(ALL_MAIL, message);
    account.sync_fully().await;
    account.bodies().await.expect("bodies download");

    assert_eq!(
        account
            .store
            .database()
            .row("SELECT body_state FROM mail_messages WHERE message_id = '502'"),
        [text("ready")]
    );
    assert_eq!(code_in(&account, account_id(), "502").await, None);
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
async fn leaves_a_newer_code_in_trash_out_of_an_inbox_conversation() {
    let mut account = with_code().await;
    let trashed = with_labels(coded("502", 5000, "hidden-code"), &["\\Trash"]);
    account.server.deliver(TRASH, trashed);
    account.sync_fully().await;
    account.bodies().await.expect("bodies download");

    assert_eq!(
        account.message("502").map(|one| one.html.is_some()),
        Some(true)
    );
    assert_eq!(code(&account).await.as_deref(), Some("old-code"));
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

#[tokio::test]
async fn threads_an_arriving_reply_that_brings_a_code() {
    let mut account = Account::icloud_without_condstore();
    account.server.deliver("INBOX", generic_message("first"));
    account.sync_fully().await;
    let mut reply = generic_reply("reply", "first");
    reply.headers.push(header("otp-token", token("042817")));
    reply.internal_date += 1000;
    account.server.deliver("INBOX", reply);
    account.sync_fully().await;

    let threads = account.threads();
    let [thread] = threads.as_slice() else {
        panic!("one conversation is listed");
    };
    assert_eq!(account.thread(thread.as_str()).message_count, 2);
    assert_eq!(
        code_in(&account, account_id(), thread.as_str())
            .await
            .as_deref(),
        Some("042817")
    );
}

#[tokio::test]
async fn offers_nothing_for_a_duplicate_field_even_with_a_code_in_the_body() {
    let mut account = Account::icloud_without_condstore();
    let body = "Your verification code is 111111";
    let mut one = with_text(generic_message("one"), body);
    one.headers.push(header("otp-token", token("000042")));
    let mut two = with_text(generic_message("two"), body);
    two.headers.push(header("otp-token", token("000042")));
    two.headers.push(header("OTP-Token", token("000043")));
    account.server.deliver("INBOX", one);
    account.server.deliver("INBOX", two);
    account.sync_fully().await;
    account.bodies().await.expect("bodies download");

    for (subject, offered) in [("one", Some("000042")), ("two", None)] {
        let (_, thread) = account.ids(subject);
        let found = code_in(&account, account_id(), thread.as_str()).await;
        assert_eq!(found.as_deref(), offered, "{subject}");
    }
}
