//! Adding an account through Microsoft: the browser, then the mailbox itself.

use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use kisa_contracts::{AccountId, AccountProvider, Reply};
use kisa_demo::server::{Command, Failure, Service};
use kisa_net::HttpError;
use serde_json::{Value, json};

use super::browser::SignInPage;
use super::world::{Build, OUTLOOK, World, id, microsoft_setup, shown};
use crate::microsoft::account::verify;
use crate::verify::MailServersCheck;

const WORK: &str = "person@contoso.example";

/// The whole sign-in for an address, with what Microsoft's redirect brings.
async fn sign_in(
    world: &World,
    email: &str,
    again: Option<&AccountId>,
    redirect: &str,
) -> Reply<()> {
    let servers = MailServersCheck {
        imap: Arc::new(world.servers.clone()),
        smtp: Arc::new(world.servers.clone()),
    };
    let browser = async {
        let page = SignInPage::read(&world.shell.next_page().await);
        page.redirect(redirect).await;
        // The sign-in ends this, not the other way round.
        std::future::pending::<()>().await;
    };
    let verified = tokio::select! {
        verified = verify(&world.accounts, &servers, &*world.shell, again, microsoft_setup(email)) => verified?,
        () = browser => unreachable!(),
    };

    world.accounts.save(verified).await
}

async fn add(world: &World, email: &str) -> Reply<()> {
    sign_in(world, email, None, "code=real").await
}

fn tokens(signed_in_as: &str) -> Value {
    let claims = json!({ "email": signed_in_as }).to_string();

    json!({
        "access_token": "access-1",
        "refresh_token": "refresh-new",
        "id_token": format!("a.{}.c", URL_SAFE_NO_PAD.encode(claims)),
    })
}

fn fail(world: &World, service: Service, failure: Failure) {
    world.servers.of(OUTLOOK).fail_commands(move |command| {
        matches!(command, Command::SignIn { service: at, .. } if *at == service).then_some(failure)
    });
}

async fn assert_refused(world: &World, reply: Reply<()>, message: &str) {
    let refusal = reply.unwrap_err();
    assert_eq!(refusal.message(), message);
    assert!(world.addresses().await.is_empty());
    assert!(world.owners.take_calls().is_empty());
}

#[tokio::test]
async fn opens_the_mailbox_with_the_token_and_stores_only_the_refresh_token() {
    let world = World::new();

    add(&world, "Person@Outlook.com").await.unwrap();

    let attempts = world.servers.attempts();
    let offered: Vec<_> = attempts
        .iter()
        .map(|attempt| (attempt.server.host.as_str(), attempt.auth.as_str()))
        .collect();
    assert_eq!(
        offered,
        [
            ("outlook.office365.com", "Person@Outlook.com token access-1"),
            ("smtp-mail.outlook.com", "Person@Outlook.com token access-1"),
        ]
    );

    let stored = world.stored(OUTLOOK).await.unwrap();
    assert_eq!(stored.sign_in, "microsoft refresh-new");
    assert_eq!(stored.account.provider, AccountProvider::Outlook);
    assert_eq!(stored.account.username, "Person@Outlook.com");
    assert_eq!(world.owners.take_calls(), ["connected person@outlook.com"]);
    // The accepted token serves the first connection: Microsoft is not asked again.
    let auth = world.sign_ins.resolve(&id(OUTLOOK)).await.unwrap();
    assert_eq!(shown(&auth), "Person@Outlook.com token access-1");
    assert_eq!(world.endpoint.count(), 1);
}

#[tokio::test]
async fn sends_a_work_address_through_microsoft_365() {
    let world = World::new();
    add(&world, WORK).await.unwrap();

    assert_eq!(
        world.stored(WORK).await.unwrap().account.smtp.host,
        "smtp.office365.com"
    );
}

#[tokio::test]
async fn signing_in_again_replaces_the_sign_in_and_nothing_else() {
    for again in [None, Some(id(OUTLOOK))] {
        let world = World::new();
        world.connect_microsoft(OUTLOOK).await;
        let before = world.stored(OUTLOOK).await.unwrap();

        sign_in(&world, OUTLOOK, again.as_ref(), "code=real")
            .await
            .unwrap();

        let after = world.stored(OUTLOOK).await.unwrap();
        assert_eq!(after.account, before.account);
        assert_eq!(after.sign_in, "microsoft refresh-new");
        let listed = world.accounts.list().await.unwrap();
        assert_eq!(listed[0].display_name.as_deref(), Some("Stored Name"));
    }
}

#[tokio::test]
async fn an_account_disconnected_during_the_sign_in_does_not_come_back() {
    let world = World::new();
    world.connect_microsoft(OUTLOOK).await;
    let account_id = id(OUTLOOK);
    let mut exchange = world.endpoint.hold().await;

    let (reply, ()) = tokio::join!(
        sign_in(&world, OUTLOOK, Some(&account_id), "code=real"),
        async {
            exchange.arrived().await;
            world.accounts.disconnect(id(OUTLOOK)).await.unwrap();
            world.owners.take_calls();
            exchange.release();
        }
    );

    assert_refused(&world, reply, "This account is no longer connected.").await;
}

#[tokio::test]
async fn refuses_an_address_with_a_password_before_opening_the_browser() {
    let world = World::new();
    world.connect_password(OUTLOOK).await;

    let refusal = add(&world, OUTLOOK).await.unwrap_err();

    assert_eq!(
        refusal.message(),
        "This address is already connected with a password."
    );
    assert_eq!(world.shell.pages_waiting(), 0);
    assert_eq!(world.endpoint.count(), 0);
}

#[tokio::test]
async fn is_unavailable_without_a_client() {
    let world = World::built(Build {
        without_microsoft: true,
        ..Build::default()
    });

    let reply = add(&world, OUTLOOK).await;

    let message = "This build of Kisa can't sign in to Microsoft accounts.";
    assert_refused(&world, reply, message).await;
    assert_eq!(world.shell.pages_waiting(), 0);
}

#[tokio::test]
async fn says_when_the_browser_signed_in_another_account() {
    let world = World::new();
    world
        .endpoint
        .answer(200, tokens("someone.else@outlook.com"));
    fail(&world, Service::Imap, Failure::SignInRefused);

    let reply = add(&world, OUTLOOK).await;

    let message = "Microsoft signed in a different account than the address you entered. Try \
                   again and choose that account.";
    assert_refused(&world, reply, message).await;
}

#[tokio::test]
async fn says_what_the_mail_servers_did_and_stores_nothing() {
    let cases = [
        (
            Service::Imap,
            Failure::SignInRefused,
            "Outlook would not open this mailbox. Turn on IMAP in Outlook.com under Settings, \
             Mail, Forwarding and IMAP, then try again.",
        ),
        (
            Service::Smtp,
            Failure::SignInRefused,
            "Outlook lets Kisa read this mailbox but not send from it. A work or school account \
             may have sending from mail apps turned off.",
        ),
        (
            Service::Imap,
            Failure::Dropped,
            "Could not reach Microsoft. Check your connection and try again.",
        ),
        (
            Service::Smtp,
            Failure::Throttled { retry_after: None },
            "Outlook is busy. Try again in a few minutes.",
        ),
    ];

    for (service, failure, message) in cases {
        let world = World::new();
        // The same account, in another case.
        world.endpoint.answer(200, tokens("PERSON@outlook.com"));
        fail(&world, service, failure);
        let reply = add(&world, OUTLOOK).await;
        assert_refused(&world, reply, message).await;
    }
}

#[tokio::test]
async fn says_what_microsoft_did_and_contacts_no_mail_server() {
    let unreachable = "Could not reach Microsoft. Check your connection and try again.";

    let world = World::new();
    let reply = sign_in(&world, OUTLOOK, None, "error=access_denied").await;
    assert_refused(&world, reply, "Microsoft sign-in was cancelled.").await;

    world
        .endpoint
        .answer(400, json!({ "error": "invalid_grant" }));
    let reply = add(&world, OUTLOOK).await;
    let message = "Microsoft did not allow the sign-in. Try again.";
    assert_refused(&world, reply, message).await;

    world
        .endpoint
        .answer(503, json!({ "error": "server_error" }));
    let reply = add(&world, OUTLOOK).await;
    assert_refused(&world, reply, unreachable).await;

    world.endpoint.fail(HttpError::Interrupted);
    let reply = add(&world, OUTLOOK).await;
    assert_refused(&world, reply, unreachable).await;

    world
        .endpoint
        .answer(200, json!({ "access_token": "access" }));
    let reply = add(&world, OUTLOOK).await;
    let message = "Microsoft did not let Kisa stay signed in. Try again.";
    assert_refused(&world, reply, message).await;

    assert!(world.servers.attempts().is_empty());
}
