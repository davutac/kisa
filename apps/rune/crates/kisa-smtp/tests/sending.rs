//! What a server does with a message, and what Kisa makes of it.

#![allow(clippy::unwrap_used)]

mod support;

use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use kisa_mail::errors::MailError;
use kisa_mail::smtp::{SmtpSendResult, SmtpTransport};

use support::{Act, At, Behaviour, FakeServer, Received, acting, client, request, token};

const EVERYTHING: &[&str] = &["PIPELINING", "SIZE 1000000", "SMTPUTF8", "AUTH PLAIN"];

fn refused(addresses: &[&str]) -> Result<SmtpSendResult, MailError> {
    Ok(SmtpSendResult {
        refused: addresses.iter().map(|to| (*to).to_owned()).collect(),
    })
}

/// The words of the `AUTH` command, the last one decoded.
fn sign_in(server: &FakeServer) -> (String, String) {
    let commands = server.commands();
    let line = commands
        .iter()
        .find(|line| line.starts_with("AUTH"))
        .unwrap();
    let words: Vec<&str> = line.split(' ').collect();
    let token = STANDARD.decode(words.get(2).unwrap()).unwrap();
    (words[1].to_owned(), String::from_utf8(token).unwrap())
}

#[tokio::test]
async fn delivers_to_every_envelope_recipient() {
    for extensions in [Behaviour::default().extensions, EVERYTHING] {
        let server = FakeServer::start(Behaviour {
            extensions,
            ..Behaviour::default()
        })
        .await;
        let to = ["a@example.com", "hidden@example.com"];
        let sent = client().send(request(&server, &to)).await;

        assert_eq!(sent, refused(&[]));
        assert_eq!(
            server.received(),
            [Received {
                from: "person@example.com".into(),
                to: to.map(str::to_owned).to_vec(),
                data: "Subject: Hello\r\n\r\nHi there".into(),
            }]
        );
    }
}

#[tokio::test]
async fn delivers_to_more_recipients_than_go_out_at_once() {
    let server = FakeServer::start(Behaviour {
        extensions: EVERYTHING,
        ..Behaviour::default()
    })
    .await;
    let to: Vec<String> = (0..120).map(|n| format!("p{n}@example.com")).collect();
    let borrowed: Vec<&str> = to.iter().map(String::as_str).collect();
    assert_eq!(
        client().send(request(&server, &borrowed)).await,
        refused(&[])
    );
    assert_eq!(server.received()[0].to, to);
}

#[tokio::test]
async fn a_message_arrives_as_written_whatever_its_lines_look_like() {
    let server = FakeServer::start(Behaviour::default()).await;
    let mut message = request(&server, &["a@example.com"]);
    message.message = Arc::from(&b"a\r\n.\r\n..b\nQUIT\r\n.\rc"[..]);
    assert_eq!(client().send(message).await, refused(&[]));
    assert_eq!(server.received()[0].data, "a\r\n.\r\n..b\r\nQUIT\r\n.\r\nc");
}

#[tokio::test]
async fn signs_in_with_the_accounts_app_password() {
    let server = FakeServer::start(Behaviour::default()).await;
    let sent = client().send(request(&server, &["a@example.com"])).await;
    assert_eq!(sent, refused(&[]));
    let expected = "\0person@example.com\0app-password".to_owned();
    assert_eq!(sign_in(&server), ("PLAIN".into(), expected));
}

#[tokio::test]
async fn signs_in_with_xoauth2_and_the_accounts_access_token() {
    let server = FakeServer::start(Behaviour::default()).await;
    let mut message = request(&server, &["a@example.com"]);
    message.auth = token();
    assert_eq!(client().send(message).await, refused(&[]));
    let expected = "user=person@example.com\u{1}auth=Bearer access-token\u{1}\u{1}".to_owned();
    assert_eq!(sign_in(&server), ("XOAUTH2".into(), expected));
}

#[tokio::test]
async fn signs_in_with_login_where_the_server_has_nothing_better() {
    let server = FakeServer::start(Behaviour {
        extensions: &["AUTH LOGIN"],
        acts: vec![
            (At::Auth, Act::Say("334 VXNlcm5hbWU6\r\n")),
            (At::AuthAnswer, Act::Say("334 UGFzc3dvcmQ6\r\n")),
            (At::AuthAnswer, Act::Say("235 2.7.0 OK\r\n")),
        ],
        ..Behaviour::default()
    })
    .await;
    let sent = client().send(request(&server, &["a@example.com"])).await;
    assert_eq!(sent, refused(&[]));
    assert_eq!(
        server.commands()[1..4],
        [
            "AUTH LOGIN".to_owned(),
            STANDARD.encode("person@example.com"),
            STANDARD.encode("app-password"),
        ]
    );
}

/// The server explains why first and refuses only when that is acknowledged.
#[tokio::test]
async fn a_refused_token_asks_for_a_new_sign_in() {
    let server = FakeServer::start(Behaviour {
        acts: vec![
            (At::Auth, Act::Say("334 eyJzdGF0dXMiOiI0MDEifQ==\r\n")),
            (At::AuthAnswer, Act::Say("535 5.7.8 Rejected\r\n")),
        ],
        ..Behaviour::default()
    })
    .await;
    let mut message = request(&server, &["a@example.com"]);
    message.auth = token();
    let sent = client().send(message).await;
    assert!(matches!(sent, Err(MailError::Auth { .. })), "{sent:?}");
    assert_eq!(server.commands().last().unwrap(), "");
    assert!(server.received().is_empty());
}

#[tokio::test]
async fn reports_recipients_the_server_refused_while_sending_to_the_rest() {
    for extensions in [Behaviour::default().extensions, EVERYTHING] {
        let server = FakeServer::start(Behaviour {
            extensions,
            acts: vec![(At::Rcpt("gone@example.com"), Act::Say("550 5.1.1 No\r\n"))],
            ..Behaviour::default()
        })
        .await;
        let to = ["gone@example.com", "a@example.com"];
        let sent = client().send(request(&server, &to)).await;
        assert_eq!(sent, refused(&["gone@example.com"]));
        assert_eq!(server.received()[0].to, ["a@example.com"]);
    }
}

/// One recipient to try again later is reason to keep the message, not to give up on it.
#[tokio::test]
async fn sorts_a_message_that_no_recipient_was_accepted_for() {
    const A: At = At::Rcpt("a@example.com");
    const B: At = At::Rcpt("b@example.com");
    for extensions in [Behaviour::default().extensions, EVERYTHING] {
        for (first, second, later) in [
            ("550 No\r\n", "551 No\r\n", false),
            ("450 Later\r\n", "550 No\r\n", true),
            ("550 No\r\n", "450 Later\r\n", true),
        ] {
            let server = FakeServer::start(Behaviour {
                extensions,
                acts: vec![(A, Act::Say(first)), (B, Act::Say(second))],
                ..Behaviour::default()
            })
            .await;
            let to = ["a@example.com", "b@example.com"];
            let error = client().send(request(&server, &to)).await.unwrap_err();
            if later {
                assert!(matches!(error, MailError::Throttled { .. }), "{error:?}");
            } else {
                assert!(matches!(error, MailError::SendRejected { .. }), "{error:?}");
                assert_eq!(error.to_string(), "The mail server refused every recipient");
            }
            assert!(!server.commands().contains(&"DATA".to_owned()));
        }
    }
}

#[tokio::test]
async fn sorts_what_a_server_answers() {
    type Is = fn(&MailError) -> bool;
    let rejected: Is = |error| matches!(error, MailError::SendRejected { .. });
    let throttled: Is = |error| matches!(error, MailError::Throttled { .. });
    let auth: Is = |error| matches!(error, MailError::Auth { .. });
    let connection: Is = |error| matches!(error, MailError::Connection { .. });
    let unknown: Is = |error| matches!(error, MailError::SendUnknown { .. });
    let protocol: Is = |error| matches!(error, MailError::Protocol { .. });

    for (at, reply, is_expected) in [
        (At::Greeting, "554 5.7.1 Go away\r\n", rejected),
        (At::Greeting, "421 4.3.2 Closing\r\n", throttled),
        (At::Greeting, "HTTP/1.1 400 Bad Request\r\n", connection),
        (At::Ehlo, "421 4.3.2 Closing\r\n", throttled),
        (At::Auth, "535 5.7.8 Rejected\r\n", auth),
        (At::Auth, "334 \r\n", auth),
        (At::Mail, "550 5.7.1 Not you\r\n", rejected),
        (At::Mail, "552 5.3.4 Too large\r\n", rejected),
        (At::Mail, "451 4.3.0 Try later\r\n", throttled),
        (At::Mail, "what?\r\n", protocol),
        (
            At::Rcpt("a@example.com"),
            "421 4.3.2 Closing\r\n",
            throttled,
        ),
        (At::Data, "451 4.3.0 Try later\r\n", throttled),
        (At::Data, "554 5.5.1 No\r\n", rejected),
        (At::End, "554 5.6.0 Message refused\r\n", rejected),
        (At::End, "451 4.3.0 Try later\r\n", throttled),
        (At::End, "354 Go on\r\n", unknown),
        (At::End, "what?\r\n", unknown),
    ] {
        let mut behaviour = acting(at, Act::Say(reply));
        if at == At::Auth {
            behaviour.acts.push((At::AuthAnswer, Act::Say("334 \r\n")));
        }
        let server = FakeServer::start(behaviour).await;
        let sent = client().send(request(&server, &["a@example.com"])).await;
        let error = sent.unwrap_err();
        assert!(is_expected(&error), "{at:?} {reply:?}: {error:?}");
        assert_eq!(server.connections(), 1);
    }
}

#[tokio::test]
async fn names_international_addresses_only_where_the_server_can_take_them() {
    let to = ["jos\u{e9}@example.com"];
    for (extensions, mail) in [
        (
            EVERYTHING,
            "MAIL FROM:<person@example.com> SMTPUTF8 SIZE=28",
        ),
        (&["AUTH PLAIN"][..], "MAIL FROM:<person@example.com>"),
    ] {
        let server = FakeServer::start(Behaviour {
            extensions,
            ..Behaviour::default()
        })
        .await;
        assert_eq!(client().send(request(&server, &to)).await, refused(&[]));
        assert_eq!(server.commands()[2], mail);
        assert_eq!(server.received()[0].to, to);
    }
}

/// 421 announces that the server is closing the connection, so the message must wait even though
/// another recipient was accepted.
#[tokio::test]
async fn keeps_the_message_when_the_server_leaves_between_recipients() {
    for extensions in [Behaviour::default().extensions, EVERYTHING] {
        let leaving = Act::Say("421 4.3.2 Closing\r\n");
        let server = FakeServer::start(Behaviour {
            extensions,
            ..acting(At::Rcpt("b@example.com"), leaving)
        })
        .await;
        let to = ["a@example.com", "b@example.com"];
        let sent = client().send(request(&server, &to)).await;
        assert!(matches!(sent, Err(MailError::Throttled { .. })), "{sent:?}");
        server.closed().await;
        assert!(server.received().is_empty());
    }
}

/// An address is written into a command, so it must not be able to end one.
#[tokio::test]
async fn never_writes_an_address_that_could_carry_a_command() {
    let server = FakeServer::start(Behaviour::default()).await;
    for (from, to) in [
        (
            "person@example.com",
            vec!["a@example.com>\r\nRCPT TO:<b@example.com"],
        ),
        ("a@example.com>\r\nDATA", vec!["a@example.com"]),
        ("person@example.com", vec!["a@example.com", " "]),
        ("person@example.com", vec![]),
    ] {
        let mut message = request(&server, &to);
        message.envelope.from = from.into();
        let sent = client().send(message).await;
        assert!(matches!(sent, Err(MailError::Protocol { .. })), "{sent:?}");
    }
    assert_eq!(server.connections(), 0);
}

#[tokio::test]
async fn an_error_repeats_nothing_the_server_said() {
    let said = "550 app-password person@example.com Hi there\r\n";
    for at in [At::Greeting, At::Auth, At::Mail, At::End] {
        let server = FakeServer::start(acting(at, Act::Say(said))).await;
        let sent = client().send(request(&server, &["a@example.com"])).await;
        let shown = sent.unwrap_err().to_string();
        assert!(
            !shown.contains("app-password") && !shown.contains("Hi there"),
            "{shown}"
        );
    }
}
