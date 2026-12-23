use kisa_mail::errors::MailError;
use kisa_mail::session::{ImapSession as _, MailboxSearch, StoreOperation};

use super::server::{HANG_UP, PLAIN, SILENCE, Server, VALIDITY};

const MESSAGE: &[u8] = b"Subject: hi\r\n\r\nK9 LOGOUT\r\n.\r\n";
const APPEND: &str = "APPEND \"Sent\" (\\Seen) <Subject: hi\r\n\r\nK9 LOGOUT\r\n.\r\n>";

async fn append(server: Server, message: &[u8]) -> (Result<(), MailError>, Vec<String>) {
    let (mut session, line) = server.session().await;
    let flags = ["\\Seen".to_owned(), "\\Recent".into(), "a b".into()];
    let result = session.append("Sent", message, &flags).await;

    (result, line.heard())
}

#[tokio::test]
async fn a_message_is_stored_byte_for_byte() {
    for capabilities in [
        PLAIN,
        "IMAP4rev1 AUTH=PLAIN LITERAL+",
        "IMAP4rev1 AUTH=PLAIN LITERAL-",
    ] {
        let (result, heard) = append(Server::new(capabilities), MESSAGE).await;

        assert_eq!(result, Ok(()));
        assert_eq!(heard, [APPEND]);
    }

    let large = vec![b'x'; 300_000];
    let (result, heard) = append(Server::new(PLAIN).capacity(1000), &large).await;
    assert_eq!(result, Ok(()));
    assert_eq!(
        heard[0].len(),
        large.len() + r#"APPEND "Sent" (\Seen) <>"#.len()
    );
}

/// A message counts as saved only when the server has it and says so.
#[tokio::test]
async fn a_message_is_saved_only_when_the_server_says_so() {
    for answer in [
        "$ NO\r\n",
        "$ NO [OVERQUOTA]\r\n",
        "$ BAD\r\n",
        "* OK\r\n* BYE\r\n",
        HANG_UP,
    ] {
        let (result, _) = append(Server::new(PLAIN).on("APPEND", &[answer]), MESSAGE).await;
        assert!(result.is_err(), "{answer}");
    }

    let server = Server::new("IMAP4rev1 AUTH=PLAIN APPENDLIMIT=10");
    let (result, heard) = append(server, MESSAGE).await;
    assert!(matches!(result, Err(MailError::Protocol { .. })));
    assert_eq!(heard, Vec::<String>::new());
}

/// Before the server asked for the message, `OK` cannot be about it.
#[tokio::test]
async fn an_ok_before_the_message_was_sent_does_not_count() {
    let (result, heard) = append(Server::new(PLAIN).go_ahead("$ OK\r\n"), MESSAGE).await;

    assert!(matches!(result, Err(MailError::Protocol { .. })));
    assert_eq!(heard, Vec::<String>::new());
}

/// Nothing a user types or a sender wrote may become a command.
#[tokio::test]
async fn text_never_becomes_a_command() {
    let hostile = "a\r\nK9 DELETE \"INBOX\"";
    let (mut session, line) = Server::new(PLAIN).session().await;
    let text = MailboxSearch::Text {
        text: hostile.into(),
    };
    let header = MailboxSearch::Header {
        name: hostile.into(),
        value: "x".into(),
    };
    let raw = ["\\Seen) K9 LOGOUT".to_owned()];

    session
        .search("INBOX", VALIDITY, &text)
        .await
        .expect("it searches");
    session
        .search("INBOX", VALIDITY, &header)
        .await
        .expect("it searches");
    session.create_mailbox(hostile).await.expect("it is made");
    let flagged = session
        .set_flags("INBOX", VALIDITY, &[5], StoreOperation::Add, &raw)
        .await;

    assert!(flagged.is_err());
    assert_eq!(
        line.heard()[1..],
        [
            &format!("UID SEARCH TEXT <{hostile}>"),
            &format!("UID SEARCH HEADER <{hostile}> \"x\""),
            r#"CREATE "a&AA0ACg-K9 DELETE \"INBOX\"""#,
            r#"SUBSCRIBE "a&AA0ACg-K9 DELETE \"INBOX\"""#,
            r#"SELECT "INBOX""#,
        ]
    );
}

#[tokio::test]
async fn text_in_any_script_is_searched_for() {
    let (mut session, line) = Server::new("IMAP4rev1 AUTH=PLAIN X-GM-EXT-1")
        .on("UID SEARCH", &["* SEARCH 9 3 9\r\n* SEARCH 4\r\n$ OK\r\n"])
        .session()
        .await;
    let raw = MailboxSearch::GmailRaw {
        query: "from:ada größe".into(),
    };

    assert_eq!(
        session.search("INBOX", VALIDITY, &raw).await,
        Ok(vec![3, 4, 9])
    );
    assert_eq!(
        line.heard()[1],
        "UID SEARCH CHARSET UTF-8 X-GM-RAW <from:ada größe>"
    );
}

/// Without Gmail's extension such a search would match nothing, and a message that is there
/// would seem to be gone.
#[tokio::test]
async fn gmails_own_commands_go_to_gmail_only() {
    let (mut session, line) = Server::new(PLAIN).session().await;
    let search = MailboxSearch::GmailMessage {
        message_id: "12".into(),
    };
    let labels = ["Work".to_owned()];

    assert!(session.search("INBOX", VALIDITY, &search).await.is_err());
    assert!(
        session
            .set_gmail_labels("INBOX", VALIDITY, &[5], StoreOperation::Add, &labels)
            .await
            .is_err()
    );
    assert!(
        line.heard()
            .iter()
            .all(|command| !command.starts_with("UID"))
    );
}

/// A label the user named `\Inbox` is not Gmail's own.
#[tokio::test]
async fn labels_keep_their_names() {
    let (mut session, line) = Server::new("IMAP4rev1 AUTH=PLAIN X-GM-EXT-1")
        .session()
        .await;
    let labels = [
        "\\Inbox".to_owned(),
        "a \"b\"".into(),
        "Büro".into(),
        "\\x y".into(),
    ];

    session
        .set_gmail_labels("INBOX", VALIDITY, &[5], StoreOperation::Remove, &labels)
        .await
        .expect("the labels are taken off");

    assert_eq!(
        line.heard()[1],
        r#"UID STORE 5 -X-GM-LABELS (\Inbox "a \"b\"" "B&APw-ro" "\\x y")"#
    );
}

/// A server may take a flag it does not keep, and it would be gone the next time.
#[tokio::test]
async fn a_flag_the_mailbox_does_not_keep_is_refused() {
    let (mut session, line) = Server::new(PLAIN)
        .on(
            "SELECT",
            &["* OK [UIDVALIDITY 7]\r\n* OK [PERMANENTFLAGS (\\Seen)]\r\n$ OK\r\n"],
        )
        .session()
        .await;
    let flags = ["\\Flagged".to_owned()];

    let result = session
        .set_flags("INBOX", VALIDITY, &[5], StoreOperation::Add, &flags)
        .await;

    assert!(matches!(result, Err(MailError::Protocol { .. })));
    assert_eq!(line.heard(), [r#"SELECT "INBOX""#]);
}

#[tokio::test]
async fn a_mailbox_that_is_there_already_is_as_good_as_made() {
    let create = async |answer: &str| {
        let (mut session, _) = Server::new(PLAIN).on("CREATE", &[answer]).session().await;
        session.create_mailbox("Archive").await
    };

    assert_eq!(create("$ NO [ALREADYEXISTS] there\r\n").await, Ok(()));
    assert!(create("$ NO [CANNOT] no\r\n").await.is_err());
}

/// The server's answer to an abandoned command would be taken for the next one's.
#[tokio::test(start_paused = true)]
async fn an_abandoned_command_ends_the_session() {
    let (mut session, line) = Server::new(PLAIN)
        .on("UID COPY", &[SILENCE])
        .session()
        .await;

    tokio::select! {
        biased;
        _ = session.copy("INBOX", VALIDITY, &[5], "Archive") => panic!("the server says nothing"),
        () = line.hears("UID COPY") => {}
    }
    line.heard();
    line.says("K5 OK\r\nK6 OK\r\n");

    assert!(!session.is_usable());
    assert!(matches!(
        session.expunge("INBOX", VALIDITY, &[5]).await,
        Err(MailError::Connection { .. })
    ));
    assert_eq!(line.heard(), Vec::<String>::new());
}

/// Answers are matched to commands by their tags.
#[tokio::test]
async fn an_answer_to_another_command_is_none() {
    let (mut session, _) = Server::new(PLAIN)
        .on("UID COPY", &["K1 OK\r\nK999 OK\r\n* OK\r\n$ NO\r\n"])
        .session()
        .await;

    assert!(
        session
            .copy("INBOX", VALIDITY, &[5], "Archive")
            .await
            .is_err()
    );
}
