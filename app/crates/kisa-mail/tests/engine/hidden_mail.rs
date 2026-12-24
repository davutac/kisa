//! Gmail lets a user hide All Mail from mail apps ("Show in IMAP", under Labels in its settings),
//! and guides for other mail apps tell them to. The Gmail dialect reads an account's mail from All
//! Mail alone. Taken as a mailbox that is gone, a hidden one would cost the account its cached
//! mail, and an account connected that way would sync Spam and Trash and look complete.

use kisa_mail::MailError;
use kisa_mail::dialects::GMAIL_ALL_MAIL_HIDDEN;
use kisa_mail::labels::create_label;
use kisa_mail::store::ThreadChanges;

use crate::support::harness::{ALL_MAIL, Account, account_id, ending, gmail_message, with_labels};
use crate::support::memory_store::{BodyState, CachedCopy};

/// A Gmail account with two messages, synced, with their bodies.
async fn synced_gmail() -> Account {
    let mut account = Account::gmail();
    account
        .server
        .deliver(ALL_MAIL, gmail_message("700", "700"));
    let filed = with_labels(gmail_message("701", "701"), &["Work"]);
    account.server.deliver(ALL_MAIL, filed);
    account.sync_fully().await;
    account.bodies().await.expect("bodies download");

    account
}

/// Every copy, and the state of each message's body.
fn cached_mail(account: &Account) -> (Vec<CachedCopy>, Vec<BodyState>) {
    let messages = account.store.messages(&account_id());

    (
        account.store.copies(&account_id()),
        messages.iter().map(|message| message.body).collect(),
    )
}

#[tokio::test]
async fn fails_the_pass_and_keeps_everything_cached() {
    let mut account = synced_gmail().await;
    let before = cached_mail(&account);
    account.server.hide(ALL_MAIL);

    let ended = account.pass().await;

    assert_eq!(
        ended,
        Err(MailError::Hidden {
            account_id: account_id(),
            message: GMAIL_ALL_MAIL_HIDDEN.to_owned(),
        })
    );
    assert!(GMAIL_ALL_MAIL_HIDDEN.contains("Show in IMAP"));
    assert_eq!(before.0.len(), 2);
    assert_eq!(before.1, [BodyState::Ready, BodyState::Ready]);
    assert_eq!(cached_mail(&account), before);
}

#[tokio::test]
async fn carries_on_where_it_was_once_all_mail_is_shown_again() {
    let mut account = synced_gmail().await;
    let before = cached_mail(&account);
    account.server.hide(ALL_MAIL);
    assert_eq!(ending(&account.pass().await), "hidden");
    account.server.show(ALL_MAIL);
    let fetches = account.server.fetches().len();

    // Known mail, in the mailbox it was in: nothing is new, and nothing is downloaded again.
    assert_eq!(account.pass().await, Ok(ThreadChanges::default()));
    assert_eq!(cached_mail(&account), before);
    assert_eq!(account.bodies().await, Ok(None));
    assert_eq!(account.server.fetches().len(), fetches);
}

#[tokio::test]
async fn never_syncs_spam_and_trash_alone_for_an_account_connected_that_way() {
    let mut account = Account::gmail();
    account
        .server
        .deliver(ALL_MAIL, gmail_message("710", "710"));
    account.server.hide(ALL_MAIL);

    assert_eq!(ending(&account.pass().await), "hidden");
    assert!(account.server.statuses().is_empty());
}

// A label change reads the mailbox list after the server has made it, so the change is on the
// server when the action fails. What it must not do is be the pass that drops All Mail's copies.
#[tokio::test]
async fn fails_a_label_change_after_the_server_took_it_without_dropping_copies() {
    let mut account = synced_gmail().await;
    let before = cached_mail(&account);
    account.server.hide(ALL_MAIL);

    let ended = create_label(&mut account.scope(), "Projects").await;

    assert_eq!(ending(&ended), "hidden");
    assert!(account.server.has_call("create Projects"));
    assert_eq!(cached_mail(&account), before);
}
