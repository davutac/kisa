use kisa_contracts::{
    AccountId, KisaEvent, Label, LabelBackground, LabelUpdate, MailboxPlace, NewLabel,
};

use crate::support::mail::{Mail, folders, gmail};
use crate::support::{World, account, key, key_of};

const INBOX: &[&str] = &["\\Inbox"];

fn new_label(account_id: &AccountId, name: &str) -> NewLabel {
    NewLabel {
        account_id: account_id.clone(),
        color: Some(LabelBackground::new("#aabbcc").expect("a colour")),
        name: name.to_owned(),
    }
}

async fn names(world: &World, account_id: &AccountId) -> Vec<String> {
    let mut names: Vec<_> = world
        .engine
        .list_labels(account_id)
        .await
        .expect("they load")
        .labels
        .into_iter()
        .filter(|label| label.kind == kisa_contracts::LabelKind::User)
        .map(|label| label.name)
        .collect();
    names.sort();

    names
}

/// Gmail does not say which mail a renamed label is on, so the background reads it again.
#[tokio::test(start_paused = true)]
async fn a_label_is_made_put_on_renamed_and_deleted_in_its_own_account_only() {
    let (me, other) = (account("me@example.com"), account("other@example.com"));
    let world = World::new([gmail(&me), gmail(&other)]);

    for id in [&me, &other] {
        Mail::new("1").deliver_to_gmail(world.server(id), INBOX);
    }
    world.engine.start().await;
    world.catch_up().await;
    let since = world.app.events.count();
    let labelled = |name: &str| MailboxPlace::Label(name.to_owned());

    let Label { id, color, .. } = world
        .engine
        .create_label(new_label(&me, "Trips"))
        .await
        .expect("it is made");
    assert_eq!(color.expect("the chosen colour").background, "#aabbcc");
    world
        .engine
        .set_thread_label(&key(&me, "1"), id.clone(), true)
        .await
        .expect("it is put on");
    assert_eq!(world.listed(&[&me], labelled("Trips")).await.len(), 1);

    let renamed = world
        .engine
        .update_label(LabelUpdate {
            account_id: me.clone(),
            color: None,
            label_id: id,
            name: "Travel".to_owned(),
        })
        .await
        .expect("it is renamed");
    assert_eq!(renamed.color.expect("it keeps it").background, "#aabbcc");
    world.catch_up().await;
    assert_eq!(world.listed(&[&me], labelled("Travel")).await.len(), 1);
    assert_eq!(names(&world, &me).await, ["Receipts", "Travel"]);

    world
        .engine
        .delete_label(&me, renamed.id)
        .await
        .expect("it is deleted");
    world.catch_up().await;
    assert_eq!(names(&world, &me).await, ["Receipts"]);
    assert_eq!(world.inbox(&me).await.len(), 1);

    assert_eq!(names(&world, &other).await, ["Receipts"]);
    let told: Vec<_> = world.app.events.all()[since..]
        .iter()
        .filter_map(|event| match event {
            KisaEvent::LabelCatalogChanged { account_id } => Some(account_id.clone()),
            _ => None,
        })
        .collect();
    assert!(told.len() >= 3 && told.iter().all(|account_id| *account_id == me));
}

/// Deleting the folder deletes what is in it, so its mail has to leave first.
#[tokio::test(start_paused = true)]
async fn a_folder_that_is_deleted_loses_none_of_its_mail() {
    let me = account("me@example.com");
    let world = World::new([folders(&me)]);
    Mail::new("only-here").deliver(world.server(&me), "Receipts");
    world.engine.start().await;
    world.catch_up().await;
    let receipts = MailboxPlace::Label("Receipts".to_owned());
    let filed = world.listed(&[&me], receipts).await;
    assert_eq!(filed.len(), 1);
    let label = world
        .engine
        .list_labels(&me)
        .await
        .expect("they load")
        .labels
        .into_iter()
        .find(|label| label.name == "Receipts")
        .expect("the folder is a label");

    world
        .engine
        .delete_label(&me, label.id)
        .await
        .expect("it is deleted");
    world.catch_up().await;

    assert!(!world.server(&me).has_mailbox("Receipts"));
    assert!(
        world
            .engine
            .load_thread(kisa_contracts::ThreadLoadRequest {
                key: key_of(&filed[0]),
                cached_only: true
            })
            .await
            .is_ok()
    );
}
