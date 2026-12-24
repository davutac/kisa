use kisa_mail::errors::MailError;
use kisa_mail::session::ImapSession as _;
use tokio::time::Instant;

use super::server::{PLAIN, SILENCE, Server};
use crate::limits;

#[tokio::test(start_paused = true)]
async fn says_goodbye_and_closes() {
    let (session, line) = Server::new(PLAIN).session().await;
    let begun = Instant::now();

    Box::new(session).close().await;

    assert_eq!(line.heard(), ["LOGOUT"]);
    assert!(begun.elapsed().is_zero());
}

/// Quit and disconnect wait for every connection to close.
#[tokio::test(start_paused = true)]
async fn does_not_wait_for_a_server_that_does_not_answer() {
    let (session, line) = Server::new(PLAIN).on("LOGOUT", &[SILENCE]).session().await;
    let begun = Instant::now();

    Box::new(session).close().await;

    assert_eq!(line.heard(), ["LOGOUT"]);
    assert_eq!(begun.elapsed(), limits::LOGOUT);
}

#[tokio::test(start_paused = true)]
async fn only_closes_a_connection_in_the_middle_of_a_command() {
    let (mut session, line) = Server::new(PLAIN).on("STATUS", &[SILENCE]).session().await;

    tokio::select! {
        biased;
        _ = session.status("INBOX") => panic!("the server says nothing"),
        () = line.hears("STATUS") => {}
    }
    line.heard();

    // Whatever is asked next, the answer to the first command would be taken for its answer.
    assert!(!session.is_usable());
    assert!(matches!(
        session.status("INBOX").await,
        Err(MailError::Connection { .. })
    ));
    Box::new(session).close().await;
    line.ends().await;
    assert_eq!(line.heard(), Vec::<String>::new());
}
