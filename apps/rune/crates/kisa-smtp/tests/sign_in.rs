//! Checking a sign-in without sending, and keeping it away from anyone listening.

#![allow(clippy::unwrap_used)]

mod support;

use kisa_contracts::ServerSecurity;
use kisa_mail::errors::MailError;
use kisa_mail::ids::AccountId;
use kisa_mail::smtp::{SmtpSignIn, SmtpSignInRequest, SmtpTransport};
use kisa_net::test_support::TestAuthority;
use kisa_smtp::SmtpClient;

use support::{Act, At, Behaviour, FakeServer, acting, client, password, request};

fn check(server: &FakeServer) -> SmtpSignInRequest {
    SmtpSignInRequest {
        account_id: AccountId::new("person@example.com").unwrap(),
        auth: password(),
        server: server.address.clone(),
    }
}

fn starttls(acts: Vec<(At, Act)>) -> Behaviour {
    Behaviour {
        security: ServerSecurity::StartTls,
        extensions: &["AUTH PLAIN"],
        acts,
    }
}

#[tokio::test]
async fn signs_in_and_leaves_without_sending() {
    for behaviour in [Behaviour::default(), starttls(Vec::new())] {
        let server = FakeServer::start(behaviour).await;
        assert_eq!(client().verify(check(&server)).await, Ok(()));
        server.closed().await;
        let commands = server.commands();
        assert_eq!(commands.last().unwrap(), "QUIT");
        assert!(!commands.iter().any(|line| line.starts_with("MAIL")));
    }
}

#[tokio::test]
async fn tells_a_refused_password_from_an_unreachable_server() {
    let refusing = acting(At::Auth, Act::Say("535 5.7.8 Rejected\r\n"));
    let server = FakeServer::start(refusing).await;
    let refused = client().verify(check(&server)).await;
    assert!(
        matches!(refused, Err(MailError::Auth { .. })),
        "{refused:?}"
    );

    let server = FakeServer::start(acting(At::Greeting, Act::Close)).await;
    let gone = client().verify(check(&server)).await;
    assert!(
        matches!(gone, Err(MailError::Connection { .. })),
        "{gone:?}"
    );
}

#[tokio::test]
async fn stopping_the_check_closes_the_connection() {
    let server = FakeServer::start(acting(At::Ehlo, Act::Hold)).await;
    let client = client();
    tokio::select! {
        _ = client.verify(check(&server)) => panic!("the server holds its answer"),
        () = server.reached() => {}
    }
    server.release();
    server.closed().await;
    assert_eq!(server.commands(), ["EHLO [127.0.0.1]"]);
}

/// Someone on the way can add to what the server says before the connection is encrypted. None of
/// it may count afterwards (RFC 3207, section 6).
#[tokio::test]
async fn ignores_what_was_added_before_the_handshake() {
    let injected = "220 Go ahead\r\n250-evil\r\n250 AUTH LOGIN\r\n235 OK\r\n";
    let server = FakeServer::start(starttls(vec![(At::StartTls, Act::Say(injected))])).await;
    let sent = client().send(request(&server, &["a@example.com"])).await;
    assert!(sent.is_ok(), "{sent:?}");
    assert_eq!(server.received().len(), 1);
    let commands = server.commands();
    assert_eq!(
        commands[..3],
        ["EHLO [127.0.0.1]", "STARTTLS", "EHLO [127.0.0.1]"]
    );
    assert!(commands[3].starts_with("AUTH PLAIN "), "{}", commands[3]);
}

#[tokio::test]
async fn never_signs_in_over_a_connection_that_was_not_encrypted() {
    for reply in [
        "454 4.7.0 Not now\r\n",
        "502 5.5.1 What?\r\n",
        "220 Go\r\n220 plain\r\n",
    ] {
        let server = FakeServer::start(starttls(vec![(At::StartTls, Act::Say(reply))])).await;
        // This client does not trust the server's certificate, for the case that it gets there.
        let client = SmtpClient::new(TestAuthority::new(2).client());
        assert!(client.verify(check(&server)).await.is_err());
        let commands = server.commands();
        assert_eq!(commands, ["EHLO [127.0.0.1]", "STARTTLS"], "{reply:?}");
    }
}

#[tokio::test]
async fn falls_back_to_helo_for_a_server_without_extensions() {
    let server = FakeServer::start(acting(At::Ehlo, Act::Say("502 5.5.1 What?\r\n"))).await;
    assert_eq!(client().verify(check(&server)).await, Ok(()));
    assert_eq!(server.commands()[1], "HELO [127.0.0.1]");
}
