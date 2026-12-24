//! Removing exactly the messages named, and moving without losing any.

use kisa_mail::errors::MailError;
use kisa_mail::session::ImapSession as _;

use super::server::{HANG_UP, PLAIN, Server, VALIDITY};

const MARK: &str = r"UID STORE 2 +FLAGS.SILENT (\Deleted)";
const UNMARK_KEPT: &str = r"UID STORE 3,9 -FLAGS.SILENT (\Deleted)";
const MARK_KEPT: &str = r"UID STORE 3,9 +FLAGS.SILENT (\Deleted)";
const SEARCH_KEPT: &str = "UID SEARCH DELETED NOT UID 2";
const FOUND_KEPT: &str = "* SEARCH 9 3\r\n$ OK\r\n";
const SELECT: &str = r#"SELECT "Trash""#;

async fn expunge(server: Server) -> (Result<(), MailError>, Vec<String>) {
    let (mut session, line) = server.session().await;
    let result = session.expunge("Trash", VALIDITY, &[2]).await;

    (result, line.heard())
}

#[tokio::test]
async fn a_server_that_can_is_told_what_to_expunge() {
    let (result, heard) = expunge(Server::new("IMAP4rev1 AUTH=PLAIN UIDPLUS")).await;

    assert_eq!(result, Ok(()));
    assert_eq!(heard, [SELECT, MARK, "UID EXPUNGE 2"]);
}

/// Thunderbird can mark mail as deleted and keep it.
#[tokio::test]
async fn mail_another_program_marked_as_deleted_is_kept() {
    let (result, heard) = expunge(Server::new(PLAIN).on("UID SEARCH", &[FOUND_KEPT])).await;

    assert_eq!(result, Ok(()));
    assert_eq!(
        heard,
        [SELECT, SEARCH_KEPT, UNMARK_KEPT, MARK, "EXPUNGE", MARK_KEPT]
    );
}

#[tokio::test]
async fn nothing_is_expunged_when_other_mail_would_go_with_it() {
    let refused = |heard: &[String]| !heard.iter().any(|command| command == "EXPUNGE");

    let (result, heard) = expunge(
        Server::new(PLAIN)
            .on("UID SEARCH", &[FOUND_KEPT])
            .on(UNMARK_KEPT, &["$ NO\r\n"]),
    )
    .await;
    assert!(matches!(result, Err(MailError::Protocol { .. })));
    assert!(refused(&heard), "{heard:?}");

    let (result, heard) = expunge(Server::new(PLAIN).on("UID SEARCH", &["$ NO\r\n"])).await;
    assert!(matches!(result, Err(MailError::Protocol { .. })));
    assert!(refused(&heard), "{heard:?}");
}

#[tokio::test]
async fn other_mail_is_marked_again_when_the_expunge_fails() {
    for failing in ["EXPUNGE", MARK] {
        let (result, heard) = expunge(
            Server::new(PLAIN)
                .on("UID SEARCH", &[FOUND_KEPT])
                .on(failing, &["$ NO\r\n"]),
        )
        .await;

        assert!(matches!(result, Err(MailError::Protocol { .. })));
        assert_eq!(heard.last().map(String::as_str), Some(MARK_KEPT));
    }
}

async fn move_two(server: Server) -> (Result<(), MailError>, Vec<String>) {
    let (mut session, line) = server.session().await;
    let result = session
        .move_messages("INBOX", VALIDITY, &[2, 4], "Archive")
        .await;

    (result, line.heard().split_off(1))
}

#[tokio::test]
async fn a_move_without_the_command_is_a_copy_and_a_removal() {
    let (result, heard) = move_two(Server::new("IMAP4rev1 AUTH=PLAIN UIDPLUS")).await;

    assert_eq!(result, Ok(()));
    assert_eq!(
        heard,
        [
            r#"UID COPY 2,4 "Archive""#,
            r"UID STORE 2,4 +FLAGS.SILENT (\Deleted)",
            "UID EXPUNGE 2,4"
        ]
    );
}

#[tokio::test]
async fn an_original_stays_unless_it_was_copied() {
    for refusal in ["$ NO [TRYCREATE] no such mailbox\r\n", "$ BAD\r\n", HANG_UP] {
        let server = Server::new("IMAP4rev1 AUTH=PLAIN UIDPLUS").on("UID COPY", &[refusal]);
        let (result, heard) = move_two(server).await;

        assert!(result.is_err());
        assert_eq!(heard, [r#"UID COPY 2,4 "Archive""#]);
    }

    // The server copied one of the two.
    let server = Server::new("IMAP4rev1 AUTH=PLAIN UIDPLUS")
        .on("UID COPY", &["$ OK [COPYUID 38 4 901] done\r\n"]);
    let (result, heard) = move_two(server).await;

    assert_eq!(result, Ok(()));
    assert_eq!(
        heard[1..],
        [r"UID STORE 4 +FLAGS.SILENT (\Deleted)", "UID EXPUNGE 4"]
    );
}

/// `CLOSE` would remove what another program marked in a mailbox selected for writing.
#[tokio::test]
async fn a_mailbox_is_left_without_expunging_it() {
    let (mut session, line) = Server::new(PLAIN).session().await;
    let seen = ["\\Seen".to_owned()];

    session
        .set_flags(
            "Old",
            VALIDITY,
            &[1],
            kisa_mail::session::StoreOperation::Add,
            &seen,
        )
        .await
        .expect("the flag is set");
    line.heard();
    session
        .rename_mailbox("Old", "New")
        .await
        .expect("it is renamed");

    assert_eq!(
        line.heard(),
        [r#"EXAMINE "Old""#, "CLOSE", r#"RENAME "Old" "New""#]
    );
}
