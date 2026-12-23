use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kisa_contracts::{EpochMs, MailServer, ServerSecurity};
use kisa_mail::errors::MailError;
use kisa_mail::session::{ImapAuth, ImapConnectRequest, ImapConnector as _, ImapSession as _};
use kisa_net::test_support::{TestAuthority, TestCertificate};
use secrecy::SecretString;
use tokio::net::TcpListener;

use super::server::{HANG_UP, Line, PASSWORD, PLAIN, Server, USER, account, password};
use crate::NetImapConnector;

const PLAIN_ANSWER: &str = "AGFkYUBleGFtcGxlLmNvbQBjb3JyZWN0IGhvcnNl";
const XOAUTH2_ANSWER: &str = "dXNlcj1hZGFAZXhhbXBsZS5jb20BYXV0aD1CZWFyZXIgdG9rZW4tMTIzAQE=";
const OAUTHBEARER_ANSWER: &str = "bixhPWFkYUBleGFtcGxlLmNvbSwBaG9zdD1tYWlsLmV4YW1wbGUuY29tAXBvcnQ9OTkzAWF1dGg9QmVhcmVyIHRva2VuLTEyMwEB";

const TOKEN_SERVER: &str = "IMAP4rev1 AUTH=XOAUTH2 SASL-IR";

fn token(expires_in: Duration) -> ImapAuth {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("the clock is past 1970");
    let expires_at = EpochMs::try_from((now + expires_in).as_millis()).expect("a time");

    ImapAuth::OAuth {
        user: USER.into(),
        access_token: SecretString::from("token-123"),
        expires_at,
    }
}

fn hour() -> Duration {
    Duration::from_secs(3600)
}

async fn failure(server: Server, auth: ImapAuth) -> (MailError, Line) {
    let (session, line) = server.connect(auth).await;

    match session {
        Ok(_) => panic!("the session must not open"),
        Err(error) => (error, line),
    }
}

/// A server that takes the password once it was sent.
fn taking_the_password(capabilities: &str) -> Server {
    Server::new(capabilities).on(PLAIN_ANSWER, &["$ OK\r\n"])
}

#[tokio::test]
async fn signs_in_with_a_password() {
    let (session, line) = taking_the_password(PLAIN).connect(password()).await;

    assert!(session.is_ok());
    assert_eq!(
        line.heard(),
        [
            "CAPABILITY",
            "AUTHENTICATE PLAIN",
            PLAIN_ANSWER,
            "CAPABILITY"
        ]
    );
}

#[tokio::test]
async fn sends_a_password_whole_whatever_is_in_it() {
    for (password, written) in [
        (r#"a"b\c"#, r#"LOGIN "ada@example.com" "a\"b\\c""#),
        ("pässword", r#"LOGIN "ada@example.com" <pässword>"#),
        (
            "a\r\nK9 LOGOUT",
            "LOGIN \"ada@example.com\" <a\r\nK9 LOGOUT>",
        ),
    ] {
        let auth = ImapAuth::Password {
            user: USER.into(),
            password: SecretString::from(password),
        };
        let (session, line) = Server::new("IMAP4rev1").connect(auth).await;

        assert!(session.is_ok());
        assert_eq!(line.heard()[1], written);
    }
}

#[tokio::test]
async fn keeps_the_password_when_the_server_takes_none() {
    let (error, line) = failure(Server::new("IMAP4rev1 LOGINDISABLED"), password()).await;

    assert!(matches!(error, MailError::Auth { .. }));
    assert_eq!(line.heard(), ["CAPABILITY"]);
}

#[tokio::test]
async fn signs_in_with_a_token() {
    let (session, line) = Server::new(TOKEN_SERVER)
        .on("AUTHENTICATE", &["$ OK\r\n"])
        .connect(token(hour()))
        .await;
    assert!(session.is_ok());
    assert_eq!(
        line.heard()[1],
        format!("AUTHENTICATE XOAUTH2 {XOAUTH2_ANSWER}")
    );

    let (session, line) = Server::new("IMAP4rev1 AUTH=XOAUTH2 AUTH=OAUTHBEARER")
        .on(OAUTHBEARER_ANSWER, &["$ OK\r\n"])
        .connect(token(hour()))
        .await;
    assert!(session.is_ok());
    assert_eq!(
        line.heard()[1..3],
        ["AUTHENTICATE OAUTHBEARER", OAUTHBEARER_ANSWER]
    );
}

/// The server explains a refused token first and waits for an answer to that. Without one the
/// sign-in would hang, and seem a broken connection instead of a refusal.
#[tokio::test(start_paused = true)]
async fn a_refused_token_is_a_refused_sign_in() {
    for (capabilities, acknowledgement) in [
        (TOKEN_SERVER, ""),
        ("IMAP4rev1 AUTH=OAUTHBEARER SASL-IR", "AQ=="),
    ] {
        let server = Server::new(capabilities)
            .on("AUTHENTICATE", &["+ eyJzdGF0dXMiOiI0MDEifQ==\r\n"])
            .on(
                "CAPABILITY",
                &[&format!("* CAPABILITY {capabilities}\r\n$ OK\r\n")],
            )
            .on(acknowledgement, &["$ NO AUTHENTICATE failed\r\n"]);
        let (error, line) = failure(server, token(hour())).await;

        assert!(matches!(error, MailError::Auth { .. }), "{error:?}");
        assert_eq!(
            line.heard().last().map(String::as_str),
            Some(acknowledgement)
        );
    }
}

/// Only a refusal asks the user to sign in again. A server that is busy, or a connection that
/// broke, says nothing about the password.
#[tokio::test]
async fn a_refused_sign_in_is_told_from_a_busy_server_and_a_broken_connection() {
    let answer = async |answer: &str| {
        let server = Server::new(PLAIN).on(PLAIN_ANSWER, &[answer]);
        failure(server, password()).await.0
    };

    for refusal in [
        "$ NO [AUTHENTICATIONFAILED] Invalid credentials\r\n",
        "$ BAD what\r\n",
    ] {
        assert!(matches!(answer(refusal).await, MailError::Auth { .. }));
    }
    for busy in [
        "$ NO [THROTTLED] later\r\n",
        "$ NO [ALERT] Too many simultaneous connections. (Failure)\r\n",
        "$ BAD Request is throttled. Suggested Backoff Time: 299961 milliseconds\r\n",
    ] {
        assert!(matches!(answer(busy).await, MailError::Throttled { .. }));
    }
    for broken in [HANG_UP, "* BYE overloaded\r\n"] {
        assert!(matches!(answer(broken).await, MailError::Connection { .. }));
    }
}

#[tokio::test]
async fn a_server_says_how_long_to_wait() {
    let server = Server::new(PLAIN).on(
        PLAIN_ANSWER,
        &["$ BAD Request is throttled. Suggested Backoff Time: 299961 milliseconds\r\n"],
    );

    assert_eq!(
        failure(server, password()).await.0,
        MailError::Throttled {
            account_id: account(),
            message: "The mail server asked Kisa to slow down".into(),
            retry_after: Some(Duration::from_millis(299_961)),
        }
    );
}

/// Exchange takes the token of an account without a mailbox, and says so one command later.
#[tokio::test]
async fn an_account_turned_away_after_its_sign_in_is_refused() {
    let server = taking_the_password("IMAP4rev1 AUTH=PLAIN NAMESPACE").on(
        "NAMESPACE",
        &["$ BAD User is authenticated but not connected.\r\n"],
    );

    assert!(matches!(
        failure(server, password()).await.0,
        MailError::Auth { .. }
    ));
}

#[tokio::test(start_paused = true)]
async fn a_server_that_does_not_greet_is_given_up() {
    for greeting in ["", "* BYE too many connections\r\n", "HTTP/1.1 400\r\n"] {
        let (error, line) = failure(Server::new(PLAIN).greeting(greeting), password()).await;

        assert!(matches!(error, MailError::Connection { .. }));
        assert_eq!(line.heard(), Vec::<String>::new());
    }
}

#[tokio::test]
async fn encrypts_before_anything_private_is_said() {
    let plain = "* CAPABILITY IMAP4rev1 STARTTLS LOGINDISABLED\r\n$ OK\r\n";
    let encrypted = "* CAPABILITY IMAP4rev1 AUTH=PLAIN\r\n$ OK\r\n";
    let (session, line) = taking_the_password(PLAIN)
        .start_tls()
        .on("CAPABILITY", &[plain, encrypted])
        .connect(password())
        .await;

    assert!(session.is_ok());
    assert_eq!(
        line.heard()[..5],
        [
            "CAPABILITY",
            "STARTTLS",
            "CAPABILITY",
            "AUTHENTICATE PLAIN",
            PLAIN_ANSWER
        ]
    );
}

/// Someone on the way can change what is said before the connection is encrypted.
#[tokio::test]
async fn sends_no_password_when_the_connection_cannot_be_encrypted() {
    let offers = "IMAP4rev1 AUTH=PLAIN STARTTLS";
    let servers = [
        // The offer was taken out.
        Server::new(PLAIN),
        Server::new(offers).on("STARTTLS", &["$ NO\r\n"]),
        Server::new(offers).greeting("* PREAUTH welcome back\r\n"),
        // What comes with the go-ahead was not sent encrypted, and would be taken as if it was.
        Server::new(offers).on(
            "STARTTLS",
            &["$ OK\r\n* CAPABILITY IMAP4rev1 AUTH=PLAIN\r\n"],
        ),
    ];

    for server in servers {
        let (error, line) = failure(server.start_tls(), password()).await;

        assert!(matches!(error, MailError::Connection { .. }), "{error:?}");
        assert!(
            line.heard()
                .iter()
                .all(|command| command == "CAPABILITY" || command == "STARTTLS")
        );
    }
}

/// What a server and an account agree on after the sign-in.
#[tokio::test]
async fn sets_the_session_up() {
    let offered = "IMAP4rev1 AUTH=PLAIN ID ENABLE CONDSTORE COMPRESS=DEFLATE UIDPLUS";
    let (session, line) = taking_the_password(offered)
        .on(
            "ID",
            &["* ID (\"name\" \"Mail\" \"version\" \"1\")\r\n$ OK\r\n"],
        )
        .connect(password())
        .await;
    let mut session = session.expect("the session opens");

    assert!(session.capabilities().contains("UIDPLUS"));
    assert_eq!(
        line.heard(),
        [
            "CAPABILITY",
            r#"ID ("name" "Kisa")"#,
            "AUTHENTICATE PLAIN",
            PLAIN_ANSWER,
            "CAPABILITY",
            "ENABLE CONDSTORE",
            "COMPRESS DEFLATE"
        ]
    );

    // Everything after this is compressed both ways.
    session
        .create_mailbox(&"long ".repeat(20_000))
        .await
        .expect("the mailbox is made");
    assert!(session.list_mailboxes().await.is_ok());
    assert_eq!(
        line.heard().last().map(String::as_str),
        Some(r#"LIST "" "*""#)
    );
}

/// Exchange ends the connection at the first command after the expiry, and whether it did what
/// the command asked for is not known then.
#[tokio::test]
async fn stops_before_its_token_expires() {
    let open = async |expires_in: u64| {
        let server = Server::new(TOKEN_SERVER).on("AUTHENTICATE", &["$ OK\r\n"]);
        let (session, line) = server.connect(token(Duration::from_secs(expires_in))).await;
        line.heard();
        (session.expect("the session opens"), line)
    };

    let (session, _) = open(3600).await;
    assert!(session.is_usable());

    // Not offered for new work, but what is under way may end.
    let (mut session, _) = open(100).await;
    assert!(!session.is_usable());
    assert!(session.list_mailboxes().await.is_ok());

    let (mut session, line) = open(10).await;
    assert!(matches!(
        session.list_mailboxes().await,
        Err(MailError::Connection { .. })
    ));
    assert_eq!(line.heard(), Vec::<String>::new());
}

/// Over a real connection, encrypted by the code the app uses.
#[tokio::test]
async fn connects_over_tls_and_only_to_a_server_it_trusts() {
    let host = "127.0.0.1";

    for (trusted, opens) in [(1, true), (2, false)] {
        let listener = TcpListener::bind((host, 0)).await.expect("a port is free");
        let port = listener.local_addr().expect("it has an address").port();
        let tls = TestAuthority::new(1).server(host, TestCertificate::Valid);
        let serving = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.expect("a client connects");
            let stream = tls.accept(stream).await.ok()?;
            Some(taking_the_password(PLAIN).serve(Box::new(stream)))
        });

        let connector = NetImapConnector::new(TestAuthority::new(trusted).client());
        let session = connector
            .connect(ImapConnectRequest {
                account_id: account(),
                auth: password(),
                server: MailServer {
                    host: host.into(),
                    port,
                    security: ServerSecurity::Tls,
                },
            })
            .await;
        let line = serving.await.expect("the server runs");

        if opens {
            let session = session.map_err(|error| format!("{error:?}"));
            session.expect("the session opens").close().await;
            let line = line.expect("the client agrees on encryption");
            assert_eq!(line.heard().last().map(String::as_str), Some("LOGOUT"));
        } else {
            assert!(matches!(session.err(), Some(MailError::Connection { .. })));
        }
    }
}

/// Servers repeat commands and mail back in what they answer.
#[tokio::test]
async fn errors_and_logs_hold_neither_the_password_nor_what_the_server_said() {
    let log = super::log::record();
    let secret = "Subject: the merger";
    let mut errors = Vec::new();

    for refusal in ["$ NO", "$ BAD", "$ NO [THROTTLED]", "* BYE"] {
        // A line another test logs for the first time just as this one begins to record can be
        // taken for one nobody wants, until asked again.
        tracing::callsite::rebuild_interest_cache();
        let refusal = format!("{refusal} {PASSWORD} {PLAIN_ANSWER} {secret}\r\n");
        let server = Server::new(PLAIN).on(PLAIN_ANSWER, &[&refusal]);
        errors.push(failure(server, password()).await.0);

        let fetched = format!("* 1 FETCH (UID 5 ENVELOPE (\"{secret}\"\r\n{refusal}");
        let (mut session, _) = Server::new(PLAIN)
            .on("UID FETCH", &[&fetched])
            .session()
            .await;
        let fetched = session.fetch_section("INBOX", 7, 5, "1", 100).await;
        errors.push(fetched.expect_err("the fetch is refused"));
    }

    let printed = errors
        .iter()
        .map(|error| format!("{error} {error:?}"))
        .chain([log.text()]);

    for text in printed {
        for private in [PASSWORD, PLAIN_ANSWER, "merger"] {
            assert!(!text.contains(private), "{text}");
        }
    }
    assert!(!log.text().is_empty());
}
