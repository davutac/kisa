//! Whether the server may have the message, at every point the connection can end.

#![allow(clippy::unwrap_used)]

mod support;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use kisa_mail::errors::MailError;
use kisa_mail::smtp::{SmtpSendRequest, SmtpTransport};
use tokio::time::Instant;

use support::{Act, At, Behaviour, FakeServer, acting, client, request};

const TO: &str = "a@example.com";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    Sent,
    /// Refused for good.
    Refused,
    /// Certainly not sent, and worth trying again.
    NotSent,
    Unknown,
}

async fn outcome(message: SmtpSendRequest) -> Outcome {
    match client().send(message).await {
        Ok(_) => Outcome::Sent,
        Err(MailError::SendRejected { .. }) => Outcome::Refused,
        Err(MailError::SendUnknown { .. }) => Outcome::Unknown,
        Err(MailError::Connection { .. } | MailError::Throttled { .. }) => Outcome::NotSent,
        Err(other) => panic!("{other:?}"),
    }
}

/// Large enough that no buffer on the way holds it all, so the server acts while it is still
/// being sent.
fn large(server: &FakeServer) -> SmtpSendRequest {
    let mut message = request(server, &[TO]);
    message.message = Arc::from(
        format!("{}\r\n", "x".repeat(70))
            .repeat(100_000)
            .into_bytes(),
    );
    message
}

#[tokio::test]
async fn knows_what_became_of_the_message_wherever_the_connection_is_cut() {
    use Outcome::{NotSent, Refused, Sent, Unknown};
    for (at, act, expected) in [
        (At::Greeting, Act::Close, NotSent),
        (At::Ehlo, Act::Close, NotSent),
        (At::Auth, Act::Close, NotSent),
        // Before MAIL is answered.
        (At::Auth, Act::SayAndClose("235 OK\r\n"), NotSent),
        (At::Mail, Act::Close, NotSent),
        (At::Mail, Act::SayAndClose("250 OK\r\n"), NotSent),
        (At::Rcpt(TO), Act::Close, NotSent),
        (At::Rcpt(TO), Act::SayAndClose("250 OK\r\n"), NotSent),
        // DATA arrived, but the server never agreed to it.
        (At::Data, Act::Close, NotSent),
        (At::Data, Act::SayAndClose("35"), NotSent),
        (At::Data, Act::SayAndClose("354 Go ahead"), NotSent),
        // Agreed, and gone at once.
        (At::Data, Act::SayAndClose("354 Go ahead\r\n"), Unknown),
        // After the final dot.
        (At::End, Act::Close, Unknown),
        (At::End, Act::SayAndClose("2"), Unknown),
        (At::End, Act::SayAndClose("250 2.0.0 OK"), Unknown),
        (At::End, Act::SayAndClose("250-2.0.0 OK\r\n"), Unknown),
        (At::End, Act::SayAndClose("55"), Unknown),
        (At::End, Act::SayAndClose("554-5.7.1 No\r\n"), Unknown),
        // Cut short, but it had said no.
        (At::End, Act::SayAndClose("554 5.7.1 No"), Refused),
        (At::End, Act::SayAndClose("451 4.3.0 La"), NotSent),
        (At::End, Act::SayAndClose("554 5.7.1 No\r\n"), Refused),
        (At::End, Act::SayAndClose("250 2.0.0 OK\r\n"), Sent),
    ] {
        for extensions in [&["AUTH PLAIN"][..], &["AUTH PLAIN", "PIPELINING"]] {
            let server = FakeServer::start(Behaviour {
                extensions,
                ..acting(at, act)
            })
            .await;
            let became = outcome(request(&server, &[TO])).await;
            assert_eq!(became, expected, "{at:?} {act:?} {extensions:?}");
            server.closed().await;
            assert_eq!(server.connections(), 1, "{at:?} {act:?}");
            let arrived = usize::from(at == At::End);
            assert_eq!(server.received().len(), arrived, "{at:?} {act:?}");
        }
    }
}

#[tokio::test]
async fn knows_what_became_of_a_message_cut_off_halfway() {
    for (act, expected) in [
        (Act::Close, Outcome::Unknown),
        (
            Act::SayAndClose("552 5.3.4 Too large\r\n"),
            Outcome::Refused,
        ),
        (Act::SayAndClose("421 4.3.2 Closing\r\n"), Outcome::NotSent),
        (Act::SayAndClose("55"), Outcome::Unknown),
        // Nobody can accept what has not arrived.
        (Act::Say("250 2.0.0 OK\r\n"), Outcome::Unknown),
    ] {
        let server = FakeServer::start(acting(At::Body, act)).await;
        assert_eq!(outcome(large(&server)).await, expected, "{act:?}");
        server.closed().await;
        assert_eq!(server.connections(), 1);
        // The end of the message never went out, so no server can take it for complete.
        assert!(server.received().is_empty(), "{act:?}");
    }
}

/// A stray reply shifts every later one by a command, until "250" to something else reads as
/// "message accepted".
#[tokio::test]
async fn never_takes_a_stray_reply_for_the_answer_about_the_message() {
    for (at, said) in [
        (At::Mail, "250 OK\r\n250 OK\r\n"),
        (At::Rcpt(TO), "250 OK\r\n250 OK\r\n"),
        (At::Data, "354 Go ahead\r\n250 OK\r\n"),
        (At::Data, "354 Go ahead\r\n25"),
    ] {
        let server = FakeServer::start(acting(at, Act::Say(said))).await;
        let became = outcome(request(&server, &[TO])).await;
        assert_eq!(became, Outcome::NotSent, "{at:?} {said:?}");
        assert!(server.received().is_empty());
    }
}

#[tokio::test]
async fn gives_up_on_a_server_that_falls_silent() {
    for (at, expected, waits) in [
        (At::Greeting, Outcome::NotSent, 30),
        (At::Mail, Outcome::NotSent, 120),
        (At::Data, Outcome::NotSent, 120),
        // Halfway through the message is timed next to `send_message`, without a socket.
        (At::End, Outcome::Unknown, 120),
    ] {
        let server = FakeServer::start(acting(at, Act::FallSilent)).await;
        let sending = tokio::spawn(outcome(large(&server)));
        server.reached().await;
        tokio::time::pause();
        let silent_since = Instant::now();
        assert_eq!(sending.await.unwrap(), expected, "{at:?}");
        let waited = silent_since.elapsed();
        tokio::time::resume();
        // The clock ran a little before it was paused.
        let allowed = Duration::from_secs(waits - 2)..Duration::from_secs(waits + 1);
        assert!(allowed.contains(&waited), "{at:?} {waited:?}");
        assert_eq!(server.connections(), 1);
    }
}

#[tokio::test]
async fn gives_up_on_a_reply_that_never_ends() {
    for (at, expected) in [
        (At::Greeting, Outcome::NotSent),
        (At::Mail, Outcome::NotSent),
        (At::End, Outcome::Unknown),
    ] {
        for endless in ["x", "250-more\r\n", "\r\n"] {
            let server = FakeServer::start(acting(at, Act::Flood(endless))).await;
            let became = outcome(request(&server, &[TO])).await;
            assert_eq!(became, expected, "{at:?} {endless:?}");
            server.closed().await;
        }
    }
}

/// Dropping the caller, as a cancelled scope does, must not cut a message in half.
#[tokio::test]
async fn finishes_a_message_whose_caller_has_gone() {
    for at in [At::Mail, At::Data, At::End] {
        let server = FakeServer::start(acting(at, Act::Hold)).await;
        let client = client();
        tokio::select! {
            _ = client.send(request(&server, &[TO])) => panic!("the server holds its answer"),
            () = server.reached() => {}
        }
        server.release();
        server.closed().await;
        assert_eq!(server.received().len(), 1, "{at:?}");
        assert_eq!(server.commands().last().unwrap(), "QUIT", "{at:?}");
        assert_eq!(server.connections(), 1);
    }
}

/// Whoever sends must have stored that before the server can have the message, and not sooner: what
/// went wrong until then did not send it.
#[tokio::test]
async fn asks_for_the_permit_only_once_the_recipients_are_accepted_and_obeys_it() {
    for (at, is_allowed, expected, asked) in [
        (At::Auth, true, Outcome::NotSent, 0),
        (At::Rcpt(TO), true, Outcome::NotSent, 0),
        (At::Data, true, Outcome::NotSent, 1),
        (At::Data, false, Outcome::NotSent, 1),
    ] {
        let server = FakeServer::start(acting(at, Act::Close)).await;
        let times = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&times);
        let mut message = request(&server, &[TO]);
        message.permit = Arc::new(move || {
            counted.fetch_add(1, Ordering::Relaxed);

            Box::pin(async move { is_allowed })
        });

        assert_eq!(outcome(message).await, expected, "{at:?}");
        assert_eq!(times.load(Ordering::Relaxed), asked, "{at:?}");
        let has_data = server.commands().iter().any(|command| command == "DATA");
        assert_eq!(has_data, asked == 1 && is_allowed, "{at:?} {is_allowed}");
    }
}
