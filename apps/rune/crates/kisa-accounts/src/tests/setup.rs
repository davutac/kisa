//! The Add account window: what it may do, and what becomes of a sign-in it starts.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use kisa_contracts::{
    AccountSetupService, MicrosoftAccountSetup, PasswordAccountSetup, Reply, SignInMethod,
};
use kisa_demo::server::{Command, Failure, Service};
use tokio::sync::oneshot;

use super::browser::SignInPage;
use super::world::{
    Build, GMAIL, ICLOUD, OUTLOOK, PASSWORD, World, id, microsoft_setup, password_setup,
};

/// Submits, and gives the answer when it comes.
fn submit(
    window: &Arc<dyn AccountSetupService>,
    setup: PasswordAccountSetup,
) -> oneshot::Receiver<Reply<()>> {
    let (answer, answered) = oneshot::channel();
    window.submit(setup, Box::new(move |reply| answer.send(reply).unwrap()));
    answered
}

fn with_microsoft(
    window: &Arc<dyn AccountSetupService>,
    setup: MicrosoftAccountSetup,
) -> oneshot::Receiver<Reply<()>> {
    let (answer, answered) = oneshot::channel();
    window.sign_in_with_microsoft(setup, Box::new(move |reply| answer.send(reply).unwrap()));
    answered
}

async fn refusal(answered: oneshot::Receiver<Reply<()>>) -> String {
    answered.await.unwrap().unwrap_err().message().to_owned()
}

async fn open(world: &World) -> Arc<dyn AccountSetupService> {
    world.setups.open().await.unwrap();
    world.shell.take_calls();
    world.shell.window()
}

async fn open_again(world: &World, address: &str) -> Arc<dyn AccountSetupService> {
    world.setups.open_sign_in(id(address)).await.unwrap();
    world.shell.take_calls();
    world.shell.window()
}

fn is_imap_sign_in(command: &Command) -> bool {
    matches!(
        command,
        Command::SignIn {
            service: Service::Imap,
            ..
        }
    )
}

fn is_smtp_sign_in(command: &Command) -> bool {
    matches!(
        command,
        Command::SignIn {
            service: Service::Smtp,
            ..
        }
    )
}

#[tokio::test]
async fn opens_no_window_in_demo_mode() {
    let world = World::built(Build {
        is_demo: true,
        ..Build::default()
    });
    world.connect_password(ICLOUD).await;

    for reply in [
        world.setups.open().await,
        world.setups.open_sign_in(id(ICLOUD)).await,
    ] {
        assert_eq!(
            reply.unwrap_err().message(),
            kisa_contracts::DEMO_MODE_REFUSAL
        );
    }
    assert!(world.shell.take_calls().is_empty());
}

#[tokio::test]
async fn a_window_knows_its_target_from_the_start() {
    let world = World::built(Build {
        without_microsoft: true,
        ..Build::default()
    });
    world.connect_password(ICLOUD).await;
    world.connect_microsoft(OUTLOOK).await;

    let target = open(&world).await.target();
    assert!(!target.microsoft_available);
    assert_eq!(target.sign_in_again, None);

    for (address, method) in [
        (ICLOUD, SignInMethod::Password),
        (OUTLOOK, SignInMethod::Microsoft),
    ] {
        let again = open_again(&world, address).await.target().sign_in_again;
        let again = again.unwrap();
        assert_eq!((again.account_id, again.method), (id(address), method));
    }

    let refusal = world.setups.open_sign_in(id("gone@example.org")).await;
    assert_eq!(
        refusal.unwrap_err().message(),
        "This account is no longer connected."
    );
}

#[tokio::test]
async fn brings_the_open_window_forward_instead_of_opening_another() {
    let world = World::new();
    world.connect_password(ICLOUD).await;

    world.setups.open().await.unwrap();
    world.setups.open().await.unwrap();
    assert_eq!(world.shell.take_calls(), ["open setup", "focus setup"]);

    // An idle window gives way to one for something else, and can do nothing any more.
    let replaced = world.shell.window();
    world.setups.open_sign_in(id(ICLOUD)).await.unwrap();
    world.setups.open_sign_in(id(ICLOUD)).await.unwrap();
    assert_eq!(world.shell.take_calls(), ["open setup", "focus setup"]);
    assert_eq!(
        refusal(submit(&replaced, password_setup(GMAIL, PASSWORD))).await,
        "Account setup is no longer open"
    );
    assert_eq!(
        refusal(with_microsoft(&replaced, microsoft_setup(OUTLOOK))).await,
        "Account setup is no longer open"
    );
    assert!(world.servers.attempts().is_empty());
}

#[tokio::test]
async fn a_window_that_did_not_open_is_forgotten() {
    let world = World::new();
    world.shell.refuses_window.store(true, Ordering::SeqCst);
    assert!(world.setups.open().await.is_err());

    world.shell.refuses_window.store(false, Ordering::SeqCst);
    world.setups.open().await.unwrap();
    assert_eq!(world.shell.take_calls(), ["open setup", "open setup"]);
}

#[tokio::test]
async fn saves_announces_and_closes_after_a_sign_in() {
    let world = World::new();
    let window = open(&world).await;

    submit(&window, password_setup(ICLOUD, PASSWORD))
        .await
        .unwrap()
        .unwrap();

    assert_eq!(world.take_announced(), [[ICLOUD]]);
    assert_eq!(world.shell.take_calls(), ["focus main", "close setup"]);
    // It is over: another submission needs another window.
    assert_eq!(
        refusal(submit(&window, password_setup(GMAIL, PASSWORD))).await,
        "Account setup is no longer open"
    );
    open(&world).await;
}

#[tokio::test]
async fn a_failure_keeps_the_window_open_for_another_try() {
    let world = World::new();
    let window = open(&world).await;
    world
        .servers
        .of(ICLOUD)
        .fail_next(is_imap_sign_in, Failure::SignInRefused);

    assert!(
        refusal(submit(&window, password_setup(ICLOUD, "wrong")))
            .await
            .starts_with("iCloud refused the password.")
    );
    assert!(world.shell.take_calls().is_empty());

    submit(&window, password_setup(ICLOUD, PASSWORD))
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn one_sign_in_runs_at_a_time_whichever_way() {
    let world = World::new();
    let window = open(&world).await;
    let mut held = world.servers.of(ICLOUD).hold_commands(is_imap_sign_in);
    let first = submit(&window, password_setup(ICLOUD, PASSWORD));
    held.reached_by(1).await;

    assert_eq!(
        refusal(submit(&window, password_setup(GMAIL, PASSWORD))).await,
        "Already signing in"
    );
    assert_eq!(
        refusal(with_microsoft(&window, microsoft_setup(OUTLOOK))).await,
        "Already signing in"
    );
    // Cancelling is for the browser's sign-in only, and another request does not replace it.
    window.cancel_microsoft_sign_in();
    world.setups.open().await.unwrap();
    assert_eq!(world.shell.take_calls(), ["focus setup"]);

    held.release();
    first.await.unwrap().unwrap();
    assert_eq!(world.addresses().await, [ICLOUD]);
    assert_eq!(world.shell.pages_waiting(), 0);
}

#[tokio::test]
async fn closing_the_window_stops_the_check_and_saves_nothing() {
    let world = World::new();
    let window = open(&world).await;
    let mut held = world.servers.of(ICLOUD).hold_commands(is_imap_sign_in);
    let answered = submit(&window, password_setup(ICLOUD, PASSWORD));
    held.reached_by(1).await;

    window.close();
    window.close();

    assert_eq!(refusal(answered).await, "Account setup was closed");
    held.release();
    assert!(world.addresses().await.is_empty());
    assert!(world.shell.take_calls().is_empty());
}

#[tokio::test]
async fn closing_while_an_accepted_sign_in_is_saved_neither_loses_it_nor_closes_a_newer_window() {
    let world = World::new();
    let window = open(&world).await;
    let change = world.accounts.changes.lock().await;
    // The servers accept it, and the save waits for another change to end. Nothing comes between
    // the server's answer over SMTP and that wait, so once this test, on the same thread, sees
    // the one, the other has begun.
    let server = world.servers.of(ICLOUD);
    server.record_commands();
    let answered = submit(&window, password_setup(ICLOUD, PASSWORD));
    while !server.commands().iter().any(is_smtp_sign_in) {
        tokio::task::yield_now().await;
    }

    window.close();
    world.setups.open().await.unwrap();
    world.shell.take_calls();
    drop(change);

    answered.await.unwrap().unwrap();
    assert_eq!(world.addresses().await, [ICLOUD]);
    assert_eq!(world.shell.take_calls(), ["focus main"]);
    // The newer window still works.
    submit(&world.shell.window(), password_setup(GMAIL, PASSWORD))
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn adds_a_microsoft_account_through_the_browser() {
    let world = World::new();
    let window = open(&world).await;
    let answered = with_microsoft(&window, microsoft_setup(OUTLOOK));
    let page = SignInPage::read(&world.shell.next_page().await);

    page.redirect("code=real").await;
    answered.await.unwrap().unwrap();

    assert_eq!(world.take_announced(), [[OUTLOOK]]);
    assert_eq!(world.shell.take_calls(), ["focus main", "close setup"]);
}

#[tokio::test]
async fn cancelling_stops_waiting_for_the_browser_and_it_can_start_again() {
    let world = World::new();
    let window = open(&world).await;
    let answered = with_microsoft(&window, microsoft_setup(OUTLOOK));
    let first = SignInPage::read(&world.shell.next_page().await);

    window.cancel_microsoft_sign_in();
    assert_eq!(refusal(answered).await, "Microsoft sign-in was cancelled.");
    assert!(!first.is_listening().await);
    // The user was in the browser.
    assert_eq!(world.shell.take_calls(), ["focus setup"]);

    let answered = with_microsoft(&window, microsoft_setup(OUTLOOK));
    let second = SignInPage::read(&world.shell.next_page().await);
    // The first tab is still open, and finishes there after all.
    let late = format!("/?code=late&state={}", first.state());
    assert!(second.get(&late).await.starts_with("HTTP/1.1 404"));
    second.redirect("code=real").await;
    answered.await.unwrap().unwrap();
    assert_eq!(world.endpoint.last()["code"], "real");
}

#[tokio::test]
async fn closing_stops_waiting_for_the_browser() {
    let world = World::new();
    let window = open(&world).await;
    let answered = with_microsoft(&window, microsoft_setup(OUTLOOK));
    let page = SignInPage::read(&world.shell.next_page().await);

    window.close();

    assert_eq!(refusal(answered).await, "Account setup was closed");
    assert!(!page.is_listening().await);
    assert!(world.shell.take_calls().is_empty());
    assert!(world.addresses().await.is_empty());
}

#[tokio::test]
async fn cancelling_after_the_redirect_still_stores_nothing() {
    let world = World::new();
    let window = open(&world).await;
    let mut exchange = world.endpoint.hold().await;
    let answered = with_microsoft(&window, microsoft_setup(OUTLOOK));
    let page = SignInPage::read(&world.shell.next_page().await);
    page.redirect("code=real").await;
    exchange.arrived().await;

    window.cancel_microsoft_sign_in();

    assert_eq!(refusal(answered).await, "Microsoft sign-in was cancelled.");
    exchange.release();
    assert!(world.addresses().await.is_empty());
    assert!(world.servers.attempts().is_empty());
}

#[tokio::test]
async fn a_window_signs_in_only_the_account_it_was_opened_for() {
    let world = World::new();
    world.connect_password(ICLOUD).await;
    world.connect_microsoft(OUTLOOK).await;

    let window = open_again(&world, ICLOUD).await;
    assert_eq!(
        refusal(submit(&window, password_setup(GMAIL, PASSWORD))).await,
        "This window signs in to another account."
    );
    assert_eq!(
        refusal(with_microsoft(&window, microsoft_setup(ICLOUD))).await,
        "This account signs in with a password."
    );
    submit(&window, password_setup("NAME@icloud.com", "new-password"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        world.stored(ICLOUD).await.unwrap().sign_in,
        "password new-password"
    );

    let window = open_again(&world, OUTLOOK).await;
    assert_eq!(
        refusal(submit(&window, password_setup(OUTLOOK, PASSWORD))).await,
        "This account signs in with Microsoft."
    );
    assert_eq!(
        refusal(with_microsoft(
            &window,
            microsoft_setup("person@contoso.example")
        ))
        .await,
        "This window signs in to another account."
    );
    assert_eq!(world.shell.pages_waiting(), 0);
    assert_eq!(world.addresses().await.len(), 2);
}

#[tokio::test]
async fn a_malformed_request_gets_one_fixed_message() {
    let world = World::new();
    let window = open(&world).await;

    assert_eq!(
        refusal(submit(&window, password_setup("name", PASSWORD))).await,
        "Check the email address, password and server settings."
    );
    assert_eq!(
        refusal(with_microsoft(&window, microsoft_setup("person"))).await,
        "Check the email address."
    );
}
