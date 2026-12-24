//! Opening an account's stored sign-in for a connection.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use kisa_mail::MailError;
use kisa_mail::session::ImapAuth;
use kisa_net::HttpError;
use secrecy::{ExposeSecret, SecretString};
use serde_json::json;

use super::world::{Build, GMAIL, ICLOUD, NOW, OUTLOOK, World, id, microsoft_sign_in, shown};
use crate::rows;
use crate::sign_ins::AccessToken;

async fn resolve(world: &World, address: &str) -> Result<String, MailError> {
    world
        .sign_ins
        .resolve(&id(address))
        .await
        .map(|auth| shown(&auth))
}

fn message(error: &MailError) -> (&'static str, &str) {
    match error {
        MailError::Auth { message, .. } => ("auth", message),
        MailError::Connection { message, .. } => ("connection", message),
        _ => ("other", ""),
    }
}

#[tokio::test]
async fn opens_the_password_for_the_stored_user_name() {
    let world = World::new();
    world.connect_password(ICLOUD).await;

    let auth = world.sign_ins.resolve(&id(ICLOUD)).await.unwrap();

    assert_eq!(shown(&auth), "login-name@icloud.com password old-password");
    assert!(!format!("{auth:?}").contains("old-password"));
}

#[tokio::test]
async fn a_blob_that_is_not_this_accounts_sign_in_never_reaches_a_server() {
    let world = World::new();
    world.connect_password(ICLOUD).await;
    world.connect_password(GMAIL).await;

    // Another account's sealed password, moved over; then no sealed text at all.
    for sql in [
        "UPDATE mail_accounts SET credentials =
           (SELECT credentials FROM mail_accounts WHERE account_id = 'person@gmail.com')
         WHERE account_id = 'name@icloud.com'",
        "UPDATE mail_accounts SET credentials = X'0102' WHERE account_id = 'name@icloud.com'",
    ] {
        world.execute(sql).await;
        let error = resolve(&world, ICLOUD).await.unwrap_err();
        assert_eq!(
            message(&error),
            (
                "auth",
                "Could not read the saved sign-in. Sign in to the account again."
            )
        );
    }
}

#[tokio::test]
async fn refuses_an_account_that_is_not_connected() {
    let error = resolve(&World::new(), ICLOUD).await.unwrap_err();

    assert_eq!(message(&error), ("auth", "This account is not connected"));
}

#[tokio::test]
async fn renews_once_for_connections_opened_together_and_stores_the_new_refresh_token() {
    let world = World::new();
    world.connect_microsoft(OUTLOOK).await;
    let mut request = world.endpoint.hold().await;

    let opened: Vec<_> = (0..4)
        .map(|_| {
            let sign_ins = Arc::clone(&world.sign_ins);
            tokio::spawn(async move { shown(&sign_ins.resolve(&id(OUTLOOK)).await.unwrap()) })
        })
        .collect();
    request.arrived().await;
    request.release();

    for auth in opened {
        assert_eq!(
            auth.await.unwrap(),
            "login-person@outlook.com token access-1"
        );
    }
    assert_eq!(world.endpoint.count(), 1);
    assert_eq!(world.endpoint.last()["refresh_token"], "refresh-old");
    assert_eq!(
        world.stored(OUTLOOK).await.unwrap().sign_in,
        "microsoft refresh-new"
    );
}

#[tokio::test]
async fn a_renewal_that_is_abandoned_does_not_block_the_next() {
    let world = World::new();
    world.connect_microsoft(OUTLOOK).await;
    let mut request = world.endpoint.hold().await;
    let abandoned = {
        let sign_ins = Arc::clone(&world.sign_ins);
        tokio::spawn(async move { sign_ins.resolve(&id(OUTLOOK)).await.map(drop) })
    };
    request.arrived().await;
    abandoned.abort();
    assert!(abandoned.await.unwrap_err().is_cancelled());

    assert!(
        resolve(&world, OUTLOOK)
            .await
            .unwrap()
            .ends_with("access-2")
    );
}

#[tokio::test]
async fn renews_a_token_that_is_about_to_run_out_with_the_newest_refresh_token() {
    let world = World::new();
    world.connect_microsoft(OUTLOOK).await;
    resolve(&world, OUTLOOK).await.unwrap();

    // The token counts as expired a minute early, and is renewed with five minutes left.
    world.now.store(NOW + 54 * 60_000 - 1, Ordering::SeqCst);
    assert!(
        resolve(&world, OUTLOOK)
            .await
            .unwrap()
            .ends_with("access-1")
    );

    world.now.store(NOW + 54 * 60_000, Ordering::SeqCst);
    assert!(
        resolve(&world, OUTLOOK)
            .await
            .unwrap()
            .ends_with("access-2")
    );
    assert_eq!(world.endpoint.last()["refresh_token"], "refresh-new");
}

#[tokio::test]
async fn a_token_a_server_refused_is_renewed_but_a_newer_one_is_kept() {
    let world = World::new();
    world.connect_microsoft(OUTLOOK).await;
    let account_id = id(OUTLOOK);
    let refused = world.sign_ins.resolve(&account_id).await.unwrap();

    world.sign_ins.refused(&account_id, &refused).await;
    assert!(
        resolve(&world, OUTLOOK)
            .await
            .unwrap()
            .ends_with("access-2")
    );

    // A second connection hears of the old token's refusal late.
    world.sign_ins.refused(&account_id, &refused).await;
    assert!(
        resolve(&world, OUTLOOK)
            .await
            .unwrap()
            .ends_with("access-2")
    );
    assert_eq!(world.endpoint.count(), 2);
}

#[tokio::test]
async fn an_account_removed_during_a_renewal_does_not_come_back() {
    let world = World::new();
    world.connect_microsoft(OUTLOOK).await;
    let mut request = world.endpoint.hold().await;
    let renewing = {
        let sign_ins = Arc::clone(&world.sign_ins);
        tokio::spawn(async move { sign_ins.resolve(&id(OUTLOOK)).await.map(drop) })
    };
    request.arrived().await;

    world.accounts.disconnect(id(OUTLOOK)).await.unwrap();
    request.release();
    let _ = renewing.await.unwrap();

    assert_eq!(world.stored(OUTLOOK).await, None);
    let error = resolve(&world, OUTLOOK).await.unwrap_err();
    assert_eq!(message(&error).1, "This account is not connected");
}

#[tokio::test]
async fn a_disconnected_accounts_token_is_not_kept_for_the_address() {
    let world = World::new();
    world.connect_microsoft(OUTLOOK).await;
    resolve(&world, OUTLOOK).await.unwrap();

    world.accounts.disconnect(id(OUTLOOK)).await.unwrap();
    world.connect_microsoft(OUTLOOK).await;

    assert!(
        resolve(&world, OUTLOOK)
            .await
            .unwrap()
            .ends_with("access-2")
    );
}

#[tokio::test]
async fn a_late_renewal_changes_nothing_about_a_newer_sign_in() {
    let world = World::new();
    world.connect_microsoft(OUTLOOK).await;
    let mut request = world.endpoint.hold().await;
    let renewing = {
        let sign_ins = Arc::clone(&world.sign_ins);
        tokio::spawn(async move { sign_ins.resolve(&id(OUTLOOK)).await.map(drop) })
    };
    request.arrived().await;

    // The user signs in again meanwhile.
    let account_id = id(OUTLOOK);
    let credentials = world
        .sign_ins
        .seal(&account_id, &microsoft_sign_in("refresh-newest"))
        .unwrap();
    world
        .write(move |transaction, now| {
            rows::replace_sign_in(transaction, &account_id, &credentials, now)
        })
        .await;
    world.sign_ins.remember(
        &id(OUTLOOK),
        AccessToken {
            access_token: SecretString::from("access-newest"),
            expires_at: NOW + 3_600_000,
        },
    );
    request.release();
    renewing.await.unwrap().unwrap();

    assert_eq!(
        world.stored(OUTLOOK).await.unwrap().sign_in,
        "microsoft refresh-newest"
    );
    assert!(
        resolve(&world, OUTLOOK)
            .await
            .unwrap()
            .ends_with("access-newest")
    );
}

#[tokio::test]
async fn asks_for_a_new_sign_in_only_when_microsoft_refuses() {
    let world = World::new();
    world.connect_microsoft(OUTLOOK).await;
    world
        .endpoint
        .answer(503, json!({ "error": "server_error" }));
    world.endpoint.answer(429, json!({ "error": "slow_down" }));
    world.endpoint.fail(HttpError::TimedOut);
    world
        .endpoint
        .answer(400, json!({ "error": "invalid_grant" }));

    for _ in 0..3 {
        let error = resolve(&world, OUTLOOK).await.unwrap_err();
        assert_eq!(
            message(&error),
            (
                "connection",
                "Could not reach Microsoft to renew the sign-in"
            )
        );
    }

    let error = resolve(&world, OUTLOOK).await.unwrap_err();
    assert_eq!(
        message(&error),
        ("auth", "Sign in to Microsoft again to keep receiving mail")
    );
    assert_eq!(
        world.stored(OUTLOOK).await.unwrap().sign_in,
        "microsoft refresh-old"
    );
}

#[tokio::test]
async fn cannot_renew_in_a_build_without_a_microsoft_client() {
    let world = World::built(Build {
        without_microsoft: true,
        ..Build::default()
    });
    world.connect_microsoft(OUTLOOK).await;

    let error = resolve(&world, OUTLOOK).await.unwrap_err();

    assert_eq!(
        message(&error),
        (
            "auth",
            "This build of Kisa can't sign in to Microsoft accounts"
        )
    );
}

#[tokio::test]
async fn an_access_token_is_never_written() {
    let world = World::new();
    world.connect_microsoft(OUTLOOK).await;
    let ImapAuth::OAuth { access_token, .. } = world.sign_ins.resolve(&id(OUTLOOK)).await.unwrap()
    else {
        panic!("a Microsoft account uses a token");
    };
    let stored = world.stored(OUTLOOK).await.unwrap();

    assert!(!stored.sign_in.contains(access_token.expose_secret()));
}
