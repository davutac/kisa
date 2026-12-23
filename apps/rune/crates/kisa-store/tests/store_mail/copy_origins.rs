//! Where copies taken to Trash or Spam came from, which Undo puts them back by.

use std::collections::BTreeMap;

use kisa_mail::ids::{AccountId, MessageId};
use kisa_mail::store::{CopyOrigin, MailStore};
use kisa_store::store::SqliteMailStore;

use crate::support::database::TestDb;
use crate::support::harness::message_id;

fn account(address: &str) -> AccountId {
    AccountId::new(address).expect("an address")
}

fn origin(message: &str, path: &str) -> CopyOrigin {
    CopyOrigin {
        mailbox_path: path.to_owned(),
        message_id: message_id(message),
    }
}

/// Message, the mailbox it is held in, and where its copies were.
type Remembered = BTreeMap<String, (String, Vec<String>)>;

async fn origins_of(store: &SqliteMailStore, account_id: &AccountId) -> Remembered {
    let ids: Vec<MessageId> = ["shared", "other"].map(message_id).to_vec();

    store
        .copy_origins(account_id, &ids)
        .await
        .into_iter()
        .map(|(id, taken)| (id.into(), (taken.held_in, taken.origins)))
        .collect()
}

fn remembered(message: &str, held_in: &str, origins: &[&str]) -> Remembered {
    let origins = origins.iter().map(|&path| path.to_owned()).collect();

    BTreeMap::from([(message.to_owned(), (held_in.to_owned(), origins))])
}

#[tokio::test]
async fn keeps_each_accounts_record_apart_and_forgets_only_what_it_is_told_to() {
    let database = TestDb::open();
    let store = database.store();
    let (ana, ben) = (account("ana@example.com"), account("ben@example.com"));
    let (shared, other) = (message_id("shared"), message_id("other"));
    store
        .remember_copy_origins(
            &ana,
            &[shared.clone(), other.clone()],
            &[
                origin("shared", "Sent Messages"),
                origin("other", "Drafts"),
                origin("shared", "Archive"),
            ],
            "Deleted Messages",
        )
        .await;
    store
        .remember_copy_origins(
            &ben,
            std::slice::from_ref(&shared),
            &[origin("shared", "Sent Items")],
            "Junk Email",
        )
        .await;
    store.forget_copy_origins(&ana, &[other]).await;

    assert_eq!(
        origins_of(&store, &ana).await,
        remembered("shared", "Deleted Messages", &["Sent Messages", "Archive"])
    );
    assert_eq!(
        origins_of(&store, &ben).await,
        remembered("shared", "Junk Email", &["Sent Items"])
    );

    // Moved again, with nothing to remember of it this time.
    store
        .remember_copy_origins(&ana, &[shared], &[], "Junk")
        .await;
    assert_eq!(origins_of(&store, &ana).await, Remembered::new());
}

#[tokio::test]
async fn drops_one_accounts_record_when_its_mail_is_cleared_and_only_its_own() {
    let database = TestDb::open();
    let store = database.store();
    let (ana, ben) = (account("ana@example.com"), account("ben@example.com"));
    let shared = [message_id("shared")];

    for account_id in [&ana, &ben] {
        store
            .remember_copy_origins(account_id, &shared, &[origin("shared", "Sent")], "Trash")
            .await;
    }

    // Work in the background clears what the user's own work remembered.
    store
        .on_lane(kisa_db::Lane::Background)
        .clear_account(&ana)
        .await
        .expect("the account is cleared");

    assert_eq!(origins_of(&store, &ana).await, Remembered::new());
    assert_eq!(
        origins_of(&store, &ben).await,
        remembered("shared", "Trash", &["Sent"])
    );
}
