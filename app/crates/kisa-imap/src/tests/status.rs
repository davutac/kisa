use kisa_mail::errors::MailError;
use kisa_mail::session::{ImapSession as _, MailboxState};

use super::server::{HANG_UP, Line, PLAIN, Server, account};

const CONDSTORE: &str = "IMAP4rev1 AUTH=PLAIN CONDSTORE";

async fn status(answer: &str) -> (Result<MailboxState, MailError>, Line) {
    let server = Server::new(CONDSTORE).on("STATUS", &[answer]);
    let (mut session, line) = server.session().await;

    (session.status("Receipts").await, line)
}

fn missing() -> MailError {
    MailError::MailboxMissing {
        account_id: account(),
        path: "Receipts".into(),
    }
}

#[tokio::test]
async fn a_whole_answer_is_read() {
    let (state, line) = status(
        "* STATUS \"Receipts\" (MESSAGES 4 UIDNEXT 12 UIDVALIDITY 7 UNSEEN 1 HIGHESTMODSEQ 90)\r\n$ OK\r\n",
    )
    .await;

    assert_eq!(
        state,
        Ok(MailboxState {
            highest_modseq: Some(90),
            messages: 4,
            path: "Receipts".into(),
            uid_next: 12,
            uid_validity: 7,
            unseen: Some(1),
        })
    );
    assert_eq!(
        line.heard(),
        ["STATUS \"Receipts\" (MESSAGES UIDNEXT UIDVALIDITY UNSEEN HIGHESTMODSEQ)"]
    );
}

/// Taken as a mod-sequence, 0 would say that nothing ever changes.
#[tokio::test]
async fn a_mailbox_without_mod_sequences_has_none() {
    let (state, _) = status(
        "* STATUS Receipts (MESSAGES 4 UIDNEXT 12 UIDVALIDITY 7 HIGHESTMODSEQ 0)\r\n$ OK\r\n",
    )
    .await;

    assert_eq!(state.map(|state| state.highest_modseq), Ok(None));
}

/// Read as an empty mailbox, such an answer would let a folder with mail in it be deleted.
#[tokio::test]
async fn an_answer_without_a_count_a_next_uid_or_a_uid_validity_is_none() {
    for items in [
        "UIDNEXT 12 UIDVALIDITY 7",
        "MESSAGES 4 UIDVALIDITY 7",
        "MESSAGES 4 UIDNEXT 12",
        "MESSAGES many UIDNEXT 12 UIDVALIDITY 7",
    ] {
        let (state, _) = status(&format!("* STATUS Receipts ({items})\r\n$ OK\r\n")).await;
        assert_eq!(state, Err(missing()), "{items}");
    }

    let (state, _) = status("$ OK\r\n").await;
    assert_eq!(state, Err(missing()));
}

/// Only a refusal says anything about the mailbox. A pass goes on without a mailbox that is
/// gone, and must stop when the connection is.
#[tokio::test]
async fn a_refusal_is_told_from_a_lost_connection_and_from_throttling() {
    assert_eq!(status("$ NO no such mailbox\r\n").await.0, Err(missing()));
    assert!(matches!(
        status(HANG_UP).await.0,
        Err(MailError::Connection { .. })
    ));
    assert!(matches!(
        status("* BYE shutting down\r\n").await.0,
        Err(MailError::Connection { .. })
    ));
    assert!(matches!(
        status("$ NO [THROTTLED] later\r\n").await.0,
        Err(MailError::Throttled { .. })
    ));
}

/// The names that go over the wire are not those the user sees.
#[tokio::test]
async fn names_are_encoded_for_the_server() {
    let server = Server::new(PLAIN).on("CREATE", &["$ OK\r\n"]);
    let (mut session, line) = server.session().await;

    session
        .create_mailbox("Entwürfe \"&\"")
        .await
        .expect("the mailbox is made");

    assert_eq!(
        line.heard(),
        [
            r#"CREATE "Entw&APw-rfe \"&-\"""#,
            r#"SUBSCRIBE "Entw&APw-rfe \"&-\"""#
        ]
    );
}
