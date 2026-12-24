//! Label colours, which only the local rows hold: what loses one loses it for good.

use kisa_mail::ids::user_label_id;
use kisa_mail::labels::rename_label;

use crate::support::database::text;
use crate::support::harness::{ALL_MAIL, Account, generic_message, gmail_message, with_labels};

fn colours(account: &Account) -> Vec<Vec<kisa_db::rusqlite::types::Value>> {
    account.store.database().rows(
        "SELECT label_id, background_color FROM mail_labels WHERE kind = 'user' ORDER BY label_id",
    )
}

#[tokio::test]
async fn colours_a_folder_when_first_seen_and_keeps_a_chosen_colour_through_later_syncs() {
    let mut account = Account::icloud_without_condstore();
    account
        .server
        .deliver("Receipts", generic_message("receipt"));
    account.sync_fully().await;
    let seeded = [[text("u:Receipts"), text("#c75f1a")]];
    assert_eq!(colours(&account), seeded);

    account
        .store
        .database()
        .execute("UPDATE mail_labels SET background_color = '#123456' WHERE kind = 'user'");
    account.pass().await.expect("the pass ends");
    assert_eq!(colours(&account), [[text("u:Receipts"), text("#123456")]]);

    account
        .store
        .database()
        .execute("UPDATE mail_labels SET background_color = NULL WHERE kind = 'user'");
    account.pass().await.expect("the pass ends");
    assert_eq!(colours(&account), seeded);
}

#[tokio::test]
async fn renaming_a_label_keeps_its_colour_and_those_under_it() {
    let mut account = Account::gmail();
    account.server.add_mailbox("Work/Sub");
    let labels = &["\\Inbox", "Work", "Work/Sub"];
    account
        .server
        .deliver(ALL_MAIL, with_labels(gmail_message("800", "800"), labels));
    account.sync_fully().await;
    account
        .store
        .database()
        .execute("UPDATE mail_labels SET background_color = '#16a766' WHERE label_id = 'u:Work'");

    rename_label(&mut account.scope(), &user_label_id("Work"), "Office")
        .await
        .expect("the label is renamed");

    assert_eq!(
        colours(&account),
        [
            [text("u:Office"), text("#16a766")],
            [text("u:Office/Sub"), text("#eddfb5")],
        ]
    );
    assert_eq!(
        account
            .store
            .database()
            .row("SELECT label_ids FROM mail_threads"),
        [text(r#"["INBOX","u:Office","u:Office/Sub"]"#)]
    );
}
