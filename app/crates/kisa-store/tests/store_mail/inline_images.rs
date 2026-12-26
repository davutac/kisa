//! Kept inline images: whose they are, and that none outlives its message or its account's use.

use kisa_db::Lane;
use kisa_db::rusqlite::types::Value;
use kisa_mail::ids::AccountId;
use kisa_mail::store::{DialectKind, MailStore};
use kisa_store::inline_images::{
    InlineImage, InlineImagePart, clear_unused_inline_images, read_inline_images,
    save_inline_images,
};

use crate::support::database::{NOW, TestDb, text};
use crate::support::harness::{ALL_MAIL, Account, account_id, gmail_message, message_id};

const LANE: Lane = Lane::Foreground;

fn logo(id: &str) -> InlineImage {
    InlineImage {
        bytes: vec![0, 159, 146, 150],
        media_type: "image/png".to_owned(),
        part: InlineImagePart {
            message_id: message_id(id),
            section: "2".to_owned(),
        },
    }
}

fn other() -> AccountId {
    AccountId::new("other@example.com").expect("an address")
}

/// Message 950, cached, with an image kept.
async fn with_kept_image() -> Account {
    let mut account = Account::gmail();
    account
        .store
        .database()
        .insert_account(&account_id(), DialectKind::Gmail);
    account
        .server
        .deliver(ALL_MAIL, gmail_message("950", "950"));
    account.sync_fully().await;
    let db = &account.store.database().db;
    save_inline_images(db, LANE, &account_id(), vec![logo("950")])
        .await
        .expect("the image is kept");

    account
}

fn kept(database: &TestDb) -> Vec<Vec<Value>> {
    database.rows("SELECT account_id, message_id FROM mail_inline_images ORDER BY 1, 2")
}

#[tokio::test]
async fn gives_an_image_back_whole_and_to_its_own_account_only() {
    let account = with_kept_image().await;
    let db = &account.store.database().db;
    let ids = vec![message_id("950"), message_id("951")];

    let own = read_inline_images(db, &account_id(), ids.clone())
        .await
        .expect("a read");
    let others = read_inline_images(db, &other(), ids).await.expect("a read");

    let [image] = own
        .into_values()
        .collect::<Vec<_>>()
        .try_into()
        .expect("one");
    assert_eq!(image.image, logo("950"));
    assert_eq!(image.used_at, NOW);
    assert!(others.is_empty());
}

// The message may be deleted while its image is being fetched.
#[tokio::test]
async fn keeps_no_image_for_a_message_that_has_left_the_cache() {
    let account = with_kept_image().await;
    let database = account.store.database();

    save_inline_images(&database.db, LANE, &account_id(), vec![logo("gone")])
        .await
        .expect("nothing is kept");
    // The message is in the cache, but another account's.
    save_inline_images(&database.db, LANE, &other(), vec![logo("950")])
        .await
        .expect("nothing is kept");

    assert_eq!(kept(database), [[text("test@example.com"), text("950")]]);
}

#[tokio::test]
async fn lets_a_messages_images_go_with_it() {
    let account = with_kept_image().await;
    let database = account.store.database();
    database.execute("DELETE FROM mail_message_locations");

    account
        .store
        .remove_messages_without_copies(&account_id(), vec![message_id("950")])
        .await
        .expect("the message goes");

    assert_eq!(kept(database), Vec::<Vec<Value>>::new());
}

#[tokio::test]
async fn clears_only_the_accounts_images_not_shown_since_the_cutoff() {
    let account = with_kept_image().await;
    let database = account.store.database();
    database.execute(
        "INSERT INTO mail_inline_images (account_id, message_id, section, media_type, data, used_at)
         VALUES ('test@example.com', 'old', '2', 'image/png', x'00', 1000),
           ('other@example.com', 'old', '2', 'image/png', x'00', 1000)",
    );

    clear_unused_inline_images(&database.db, LANE, &account_id(), 2000)
        .await
        .expect("a write");

    assert_eq!(
        kept(database),
        [
            [text("other@example.com"), text("old")],
            [text("test@example.com"), text("950")],
        ]
    );
}
