//! Adding an account with an app password, and giving a connected one a new password.

use std::sync::Arc;

use kisa_contracts::{
    AccountProvider, AppPassword, DisplayName, MailServers, PasswordAccountSetup, Reply,
    ServerSecurity, Zeroizing,
};
use kisa_demo::server::{Command, Failure, Service};
use kisa_mail::store::DialectKind;

use super::world::{
    GMAIL, ICLOUD, OTHER, OUTLOOK, PASSWORD, World, id, password_setup, typed_servers,
};
use crate::password::{verify_again, verify_new};
use crate::verify::MailServersCheck;

fn check(world: &World) -> MailServersCheck {
    MailServersCheck {
        imap: Arc::new(world.servers.clone()),
        smtp: Arc::new(world.servers.clone()),
    }
}

async fn add(world: &World, setup: PasswordAccountSetup) -> Reply<()> {
    let verified = verify_new(&world.accounts, &check(world), setup).await?;
    world.accounts.save(verified).await
}

async fn sign_in_again(world: &World, address: &str, password: &str) -> Reply<()> {
    let verified = verify_again(
        &world.accounts,
        &check(world),
        &id(address),
        password_setup(address, password),
    )
    .await?;
    world.accounts.save(verified).await
}

fn with_servers(email: &str, servers: MailServers) -> PasswordAccountSetup {
    PasswordAccountSetup {
        servers: Some(servers),
        ..password_setup(email, PASSWORD)
    }
}

fn fail(world: &World, address: &str, service: Service, failure: Failure) {
    world.servers.of(address).fail_commands(move |command| {
        matches!(command, Command::SignIn { service: at, .. } if *at == service).then_some(failure)
    });
}

/// Checks that a refusal has this message, and that nothing was stored or started.
async fn assert_refused(world: &World, reply: Reply<()>, message: &str) {
    let refusal = reply.unwrap_err();
    assert_eq!(refusal.message(), message);
    assert!(!format!("{refusal:?}").contains("efgh"));
    assert!(world.addresses().await.is_empty());
    assert!(world.owners.take_calls().is_empty());
}

#[tokio::test]
async fn signs_in_to_both_of_icloud_s_servers_then_stores_the_sealed_password() {
    let world = World::new();

    add(
        &world,
        PasswordAccountSetup {
            name: Some(DisplayName::new(" My Name ").unwrap()),
            ..password_setup("Name@iCloud.com", PASSWORD)
        },
    )
    .await
    .unwrap();

    let attempts = world.servers.attempts();
    let hosts: Vec<_> = attempts
        .iter()
        .map(|attempt| (attempt.server.host.as_str(), attempt.server.port))
        .collect();
    assert_eq!(
        hosts,
        [("imap.mail.me.com", 993), ("smtp.mail.me.com", 587)]
    );
    // Apple's spaces and the address are as typed.
    for attempt in &attempts {
        assert_eq!(attempt.auth, format!("Name@iCloud.com password {PASSWORD}"));
    }

    let stored = world.stored(ICLOUD).await.unwrap();
    assert_eq!(stored.sign_in, format!("password {PASSWORD}"));
    assert_eq!(stored.account.provider, AccountProvider::Icloud);
    assert_eq!(stored.account.dialect, DialectKind::Generic);
    assert_eq!(stored.account.username, "Name@iCloud.com");
    assert_eq!(stored.account.smtp.security, ServerSecurity::StartTls);
    let listed = world.accounts.list().await.unwrap();
    assert_eq!(listed[0].display_name.as_deref(), Some("My Name"));
    assert_eq!(world.owners.take_calls(), ["connected name@icloud.com"]);
    assert_eq!(world.take_announced(), [[ICLOUD]]);
}

#[tokio::test]
async fn the_password_is_not_in_the_database_file_as_typed() {
    let world = World::new();
    add(&world, password_setup(ICLOUD, PASSWORD)).await.unwrap();

    let found = world
        .count("SELECT count(*) FROM mail_accounts WHERE instr(credentials, CAST('efgh' AS BLOB))")
        .await;
    assert_eq!(found, 0);
}

#[tokio::test]
async fn uses_typed_servers_for_another_provider_and_never_for_a_known_one() {
    let world = World::new();
    add(&world, with_servers(OTHER, typed_servers()))
        .await
        .unwrap();
    add(&world, with_servers("name@me.com", typed_servers()))
        .await
        .unwrap();

    let other = world.stored(OTHER).await.unwrap().account;
    assert_eq!((other.imap, other.smtp), {
        let servers = typed_servers();
        (servers.imap, servers.smtp)
    });
    assert_eq!(other.provider, AccountProvider::Imap);

    let known = world.stored("name@me.com").await.unwrap().account;
    assert_eq!(known.imap.host, "imap.mail.me.com");
    assert_eq!(known.provider, AccountProvider::Icloud);
    assert!(
        world.servers.attempts()[2..]
            .iter()
            .all(|attempt| attempt.server.host.ends_with(".mail.me.com"))
    );
}

#[tokio::test]
async fn says_what_failed_and_stores_nothing() {
    let throttled = Failure::Throttled { retry_after: None };
    let cases = [
        (
            ICLOUD,
            Service::Imap,
            Failure::SignInRefused,
            "iCloud refused the password. Use an app-specific password, not your Apple Account password.",
        ),
        (
            ICLOUD,
            Service::Smtp,
            Failure::SignInRefused,
            "iCloud refused the password. Use an app-specific password, not your Apple Account password.",
        ),
        (
            ICLOUD,
            Service::Smtp,
            Failure::Dropped,
            "Could not reach iCloud Mail. Check your connection and try again.",
        ),
        (
            GMAIL,
            Service::Imap,
            Failure::SignInRefused,
            "Gmail refused the password. Use an app password, not your Google Account password.",
        ),
        (
            OTHER,
            Service::Imap,
            Failure::SignInRefused,
            "The mail server refused the email address or password.",
        ),
        (
            OTHER,
            Service::Imap,
            Failure::Dropped,
            "Could not reach the incoming mail server. Check its settings and your connection.",
        ),
        (
            OTHER,
            Service::Smtp,
            Failure::Dropped,
            "Could not reach the outgoing mail server. Check its settings and your connection.",
        ),
        (
            OTHER,
            Service::Imap,
            throttled,
            "The mail server is busy. Try again in a few minutes.",
        ),
    ];

    for (address, service, failure, message) in cases {
        let world = World::new();
        fail(&world, address, service, failure);
        let reply = add(&world, with_servers(address, typed_servers())).await;
        assert_refused(&world, reply, message).await;
    }
}

#[tokio::test]
async fn refuses_a_connected_address_before_contacting_a_server() {
    let world = World::new();
    world.connect_password(ICLOUD).await;

    let refusal = add(&world, password_setup("NAME@icloud.com", PASSWORD))
        .await
        .unwrap_err();

    assert_eq!(refusal.message(), "This account is already connected.");
    assert!(world.servers.attempts().is_empty());
}

#[tokio::test]
async fn does_not_save_over_an_address_connected_during_the_check() {
    let world = World::new();
    let verified = verify_new(
        &world.accounts,
        &check(&world),
        password_setup(ICLOUD, PASSWORD),
    )
    .await
    .unwrap();
    world.connect_password(ICLOUD).await;
    let before = world.stored(ICLOUD).await;

    let refusal = world.accounts.save(verified).await.unwrap_err();

    assert_eq!(refusal.message(), "This account is already connected.");
    assert_eq!(world.stored(ICLOUD).await, before);
    assert!(world.owners.take_calls().is_empty());
}

#[tokio::test]
async fn gmail_gets_the_password_without_the_spaces_google_shows() {
    let world = World::new();
    // Google's page pastes no-break spaces.
    add(&world, password_setup(GMAIL, "abcd efgh\u{a0}ijkl mnop"))
        .await
        .unwrap();

    for attempt in world.servers.attempts() {
        assert_eq!(attempt.auth, "person@gmail.com password abcdefghijklmnop");
    }
    let stored = world.stored(GMAIL).await.unwrap();
    assert_eq!(stored.sign_in, "password abcdefghijklmnop");
    assert_eq!(stored.account.dialect, DialectKind::Gmail);
    assert_eq!(stored.account.provider, AccountProvider::Gmail);
}

#[tokio::test]
async fn refuses_a_gmail_account_that_hides_all_mail() {
    let world = World::new();

    let reply = add(&world, password_setup("hidden@gmail.com", PASSWORD)).await;

    let message = format!(
        "{} Then try again.",
        kisa_mail::dialects::GMAIL_ALL_MAIL_HIDDEN
    );
    assert_refused(&world, reply, &message).await;
}

#[tokio::test]
async fn a_workspace_domain_on_googles_servers_is_gmail() {
    let world = World::new();
    let mut servers = typed_servers();
    servers.imap.host = "IMAP.gmail.com".to_owned();
    let address = "person@workspace.example";

    fail(&world, address, Service::Imap, Failure::SignInRefused);
    let reply = add(&world, with_servers(address, servers.clone())).await;
    let message =
        "Gmail refused the password. Use an app password, not your Google Account password.";
    assert_refused(&world, reply, message).await;

    world.servers.of(address).clear_hooks();
    add(&world, with_servers(address, servers)).await.unwrap();
    let stored = world.stored(address).await.unwrap();
    assert_eq!(stored.sign_in, "password abcdefghijklmnop");
    assert_eq!(stored.account.provider, AccountProvider::Gmail);
    assert_eq!(stored.account.dialect, DialectKind::Gmail);
}

#[tokio::test]
async fn refuses_what_cannot_work_without_contacting_a_server() {
    let world = World::new();
    let mut microsoft = typed_servers();
    microsoft.imap.host = "Outlook.Office365.com".to_owned();
    let mut no_host = typed_servers();
    no_host.imap.host = "imap example.org".to_owned();
    let mut no_port = typed_servers();
    no_port.smtp.port = 0;
    let invalid = "Check the email address, password and server settings.";
    let use_microsoft =
        "Outlook and Microsoft 365 accounts sign in with Microsoft, not a password.";

    for (setup, message) in [
        (
            password_setup(OTHER, PASSWORD),
            "Enter the incoming and outgoing server settings.",
        ),
        (password_setup(OUTLOOK, PASSWORD), use_microsoft),
        (
            with_servers("person@contoso.example", microsoft),
            use_microsoft,
        ),
        (with_servers(OTHER, no_host), invalid),
        (with_servers(OTHER, no_port), invalid),
        (password_setup("name", PASSWORD), invalid),
        (password_setup(" name@icloud.com", PASSWORD), invalid),
        (
            password_setup("name@icloud.com\r\nA1 LOGOUT", PASSWORD),
            invalid,
        ),
    ] {
        let reply = add(&world, setup).await;
        assert_refused(&world, reply, message).await;
    }
    assert!(world.servers.attempts().is_empty());
    assert!(AppPassword::new(Zeroizing::new(format!("{PASSWORD}\r\nA1 LOGOUT"))).is_err());
}

#[tokio::test]
async fn a_new_password_replaces_the_old_and_nothing_else() {
    let world = World::new();
    world.connect_password(ICLOUD).await;
    let before = world.stored(ICLOUD).await.unwrap();

    sign_in_again(&world, ICLOUD, "new-password").await.unwrap();

    let after = world.stored(ICLOUD).await.unwrap();
    assert_eq!(after.sign_in, "password new-password");
    assert_eq!(after.account, before.account);
    let listed = world.accounts.list().await.unwrap();
    assert_eq!(listed[0].display_name.as_deref(), Some("Stored Name"));
    // It was checked with the stored servers and user name.
    let attempts = world.servers.attempts();
    assert_eq!(attempts[0].server, before.account.imap);
    assert_eq!(attempts[1].server, before.account.smtp);
    assert_eq!(
        attempts[0].auth,
        "login-name@icloud.com password new-password"
    );
    assert_eq!(world.owners.take_calls(), ["connected name@icloud.com"]);
}

#[tokio::test]
async fn a_password_that_does_not_work_leaves_the_old_sign_in() {
    let world = World::new();
    world.connect_password(OTHER).await;
    let before = world.stored(OTHER).await;

    fail(&world, OTHER, Service::Smtp, Failure::SignInRefused);
    let refusal = sign_in_again(&world, OTHER, "wrong").await.unwrap_err();
    assert_eq!(
        refusal.message(),
        "The mail server refused the email address or password."
    );
    assert_eq!(world.stored(OTHER).await, before);
}

#[tokio::test]
async fn a_server_of_another_kind_leaves_the_old_sign_in() {
    let world = World::new();
    // Stored as plain IMAP, and now answering as Gmail.
    world.connect_password("person@workspace.example").await;
    let before = world.stored("person@workspace.example").await;

    let refusal = sign_in_again(&world, "person@workspace.example", "new")
        .await
        .unwrap_err();

    assert_eq!(
        refusal.message(),
        "The mail server no longer answers as it did when this account was added. Disconnect the \
         account and add it again."
    );
    assert_eq!(world.stored("person@workspace.example").await, before);
}

#[tokio::test]
async fn a_gmail_account_that_hides_all_mail_still_takes_a_new_password() {
    let world = World::new();
    world.connect_password("hidden@gmail.com").await;

    sign_in_again(&world, "hidden@gmail.com", "new")
        .await
        .unwrap();

    let stored = world.stored("hidden@gmail.com").await.unwrap();
    assert_eq!(stored.sign_in, "password new");
}

#[tokio::test]
async fn signing_in_again_needs_a_connected_password_account() {
    let world = World::new();
    world.connect_microsoft(OUTLOOK).await;

    let refusal = sign_in_again(&world, ICLOUD, "new").await.unwrap_err();
    assert_eq!(refusal.message(), "This account is no longer connected.");
    let refusal = sign_in_again(&world, OUTLOOK, "new").await.unwrap_err();
    assert_eq!(refusal.message(), "This account signs in with Microsoft.");
    assert!(world.servers.attempts().is_empty());
}

#[tokio::test]
async fn an_account_disconnected_during_the_check_does_not_come_back() {
    let world = World::new();
    world.connect_password(ICLOUD).await;
    let verified = verify_again(
        &world.accounts,
        &check(&world),
        &id(ICLOUD),
        password_setup(ICLOUD, "new"),
    )
    .await
    .unwrap();
    world.accounts.disconnect(id(ICLOUD)).await.unwrap();
    world.owners.take_calls();

    let refusal = world.accounts.save(verified).await.unwrap_err();

    assert_eq!(refusal.message(), "This account is no longer connected.");
    assert!(world.addresses().await.is_empty());
    assert!(world.owners.take_calls().is_empty());
}
