//! Label colours, which only the local rows hold: what loses one loses it for good.

use kisa_mail::ids::user_label_id;
use kisa_mail::labels::rename_label;
use kisa_shared::label_color::seeded_label_color;

use crate::support::database::text;
use crate::support::harness::{ALL_MAIL, Account, generic_message, gmail_message, with_labels};

fn colours(account: &Account) -> Vec<Vec<kisa_db::rusqlite::types::Value>> {
    account.store.database().rows(
        "SELECT label_id, background_color FROM mail_labels WHERE kind = 'user' ORDER BY label_id",
    )
}

// What the Electron app gives these names: both apps colour the same rows, and All Accounts shows
// one colour for a label several accounts share.
#[test]
fn a_name_seeds_the_colour_the_electron_app_gives_it() {
    for (name, colour) in [
        ("Work", "#4c1f8e"),
        ("  wORK ", "#4c1f8e"),
        ("Work/Sub", "#eddfb5"),
        ("Receipts", "#c75f1a"),
        ("Office", "#f6acc9"),
        ("Trips", "#ed82c4"),
        ("Ünïcode Straße", "#8c4e22"),
        ("İstanbul", "#ae88e7"),
        ("日本語", "#b5efb3"),
        ("🙂 emoji", "#c31d41"),
        ("ΟΔΟΣ", "#e1adf5"),
        ("a", "#df90ab"),
        ("zz9", "#1b9393"),
        ("", "#e7e986"),
    ] {
        assert_eq!(seeded_label_color(name).as_str(), colour, "{name:?}");
    }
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
