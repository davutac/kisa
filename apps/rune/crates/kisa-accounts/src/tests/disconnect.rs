use std::sync::Arc;

use kisa_contracts::TrustedImageSender;
use kisa_store::trusted_senders::{list_trusted_image_senders, trust_image_sender};

use super::world::{GMAIL, ICLOUD, OUTLOOK, World, id, password_setup};

const SETTINGS: &str = "SELECT count(*) FROM account_settings";

async fn world_with_two_accounts() -> World {
    let world = World::new();
    world.connect_password(GMAIL).await;
    world.connect_password(ICLOUD).await;
    world
        .execute(
            "INSERT INTO account_settings (account_email, updated_at)
             VALUES ('person@gmail.com', 0), ('name@icloud.com', 0)",
        )
        .await;
    for address in [GMAIL, ICLOUD] {
        let sender = TrustedImageSender {
            account_id: id(address),
            sender_email: "sender@example.com".to_owned(),
        };
        trust_image_sender(&world.db, &sender).await.unwrap();
    }

    world
}

#[tokio::test]
async fn removes_an_account_and_everything_kept_for_it_in_order() {
    let world = world_with_two_accounts().await;

    let remaining = world.accounts.disconnect(id(ICLOUD)).await.unwrap();

    assert_eq!(super::world::addresses(&remaining), [GMAIL]);
    assert_eq!(world.take_announced(), [[GMAIL]]);
    assert_eq!(
        world.owners.take_calls(),
        [
            "suspend name@icloud.com",
            "mail name@icloud.com",
            "scheduled name@icloud.com",
            "drafts name@icloud.com",
            "resume name@icloud.com",
        ]
    );
    // The other account keeps everything.
    assert_eq!(world.count(SETTINGS).await, 1);
    let trusted = list_trusted_image_senders(&world.db).await.unwrap();
    assert_eq!(trusted.len(), 1);
    assert!(world.stored(GMAIL).await.is_some());
    assert!(world.servers.attempts().is_empty());
}

#[tokio::test]
async fn deletes_nothing_until_the_accounts_work_has_stopped() {
    let world = world_with_two_accounts().await;
    let writer = world.owners.busy.lock().await;
    let mut disconnecting = Box::pin(world.accounts.disconnect(id(ICLOUD)));

    tokio::select! {
        biased;
        _ = &mut disconnecting => panic!("it did not wait for the writer"),
        accounts = world.addresses() => assert_eq!(accounts, [GMAIL, ICLOUD]),
    }
    drop(writer);

    disconnecting.await.unwrap();
    assert_eq!(world.addresses().await, [GMAIL]);
}

#[tokio::test]
async fn a_failed_step_leaves_as_little_as_possible_and_is_reported() {
    let world = world_with_two_accounts().await;
    *world.owners.fails.lock().unwrap() = Some("mail");

    let failure = world.accounts.disconnect(id(ICLOUD)).await.unwrap_err();

    assert_eq!(failure.message(), "Could not delete it");
    assert_eq!(world.count(SETTINGS).await, 1);
    let calls = world.owners.take_calls();
    assert!(calls.contains(&"drafts name@icloud.com".to_owned()));
    assert_eq!(calls.last().unwrap(), "resume name@icloud.com");
    // The account is gone, so no window goes on showing it.
    assert_eq!(world.take_announced(), [[GMAIL]]);
}

#[tokio::test]
async fn runs_to_the_end_when_the_caller_stops_waiting() {
    let world = world_with_two_accounts().await;
    let writer = world.owners.busy.lock().await;
    let abandoned = {
        let accounts = Arc::clone(&world.accounts);
        tokio::spawn(async move { accounts.disconnect(id(ICLOUD)).await.map(drop) })
    };
    // Waits until the disconnect holds the lock that changes take.
    while world.accounts.changes.try_lock().is_ok() {
        tokio::task::yield_now().await;
    }
    abandoned.abort();
    drop(writer);

    // Free again once it is through.
    drop(world.accounts.changes.lock().await);
    assert_eq!(world.stored(ICLOUD).await, None);
    assert_eq!(world.count(SETTINGS).await, 1);
}

#[tokio::test]
async fn an_address_added_during_its_disconnect_keeps_its_new_mail() {
    let world = world_with_two_accounts().await;
    let writer = world.owners.busy.lock().await;
    let disconnecting = {
        let accounts = Arc::clone(&world.accounts);
        tokio::spawn(async move { accounts.disconnect(id(ICLOUD)).await.map(drop) })
    };
    while world.accounts.changes.try_lock().is_ok() {
        tokio::task::yield_now().await;
    }

    // Verified just as the old account's row goes, and saved after the last of its data.
    let mut verified = crate::password::verify_new(
        &world.accounts,
        &crate::verify::MailServersCheck {
            imap: Arc::new(world.servers.clone()),
            smtp: Arc::new(world.servers.clone()),
        },
        password_setup("name@me.com", "new-password"),
    )
    .await
    .unwrap();
    verified.account.account_id = id(ICLOUD);
    let saving = {
        let accounts = Arc::clone(&world.accounts);
        tokio::spawn(async move { accounts.save(verified).await })
    };
    drop(writer);
    disconnecting.await.unwrap().unwrap();
    saving.await.unwrap().unwrap();

    let calls = world.owners.take_calls();
    let place = |call: &str| calls.iter().position(|made| made == call).unwrap();
    assert!(place("drafts name@icloud.com") < place("connected name@icloud.com"));
    assert!(world.addresses().await.contains(&ICLOUD.to_owned()));
}

#[tokio::test]
async fn removing_a_microsoft_account_asks_microsoft_nothing() {
    let world = World::new();
    world.connect_microsoft(OUTLOOK).await;

    world.accounts.disconnect(id(OUTLOOK)).await.unwrap();

    assert_eq!(world.endpoint.count(), 0);
    assert_eq!(world.shell.pages_waiting(), 0);
}
