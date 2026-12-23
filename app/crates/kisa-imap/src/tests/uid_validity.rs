//! A UID names a message only under the UIDVALIDITY it was read under. Under another one the
//! same number is other mail, which nothing may be done to.

use kisa_mail::errors::MailError;
use kisa_mail::session::{
    FetchFields, ImapSession as _, MailboxSearch, StoreOperation, UidSelection,
};

use super::server::{HANG_UP, Line, PLAIN, Server, VALIDITY, account, selected};
use crate::session::Session;

const OLD: u64 = VALIDITY;
const NEW: u64 = 8;

type Call = (&'static str, Result<(), MailError>);

fn flags() -> FetchFields {
    FetchFields {
        flags: true,
        ..FetchFields::default()
    }
}

/// Every call that takes a UID, one after another.
async fn call_all(session: &mut Session, validity: u64) -> Vec<Call> {
    let seen = ["\\Seen".to_owned()];
    let label = ["Work".to_owned()];
    let selection = UidSelection::Uids(vec![5]);
    let add = StoreOperation::Add;

    vec![
        (
            "copy",
            session.copy("INBOX", validity, &[5], "Archive").await,
        ),
        ("expunge", session.expunge("INBOX", validity, &[5]).await),
        (
            "move",
            session
                .move_messages("INBOX", validity, &[5], "Archive")
                .await,
        ),
        (
            "set flags",
            session.set_flags("INBOX", validity, &[5], add, &seen).await,
        ),
        (
            "set labels",
            session
                .set_gmail_labels("INBOX", validity, &[5], add, &label)
                .await,
        ),
        (
            "fetch",
            session
                .fetch("INBOX", validity, &selection, &flags(), None)
                .await
                .map(|_| ()),
        ),
        (
            "fetch section",
            session
                .fetch_section("INBOX", validity, 5, "1", 100)
                .await
                .map(|_| ()),
        ),
        (
            "search",
            session
                .search("INBOX", validity, &MailboxSearch::All)
                .await
                .map(|_| ()),
        ),
    ]
}

fn server() -> Server {
    Server::new("IMAP4rev1 AUTH=PLAIN UIDPLUS MOVE X-GM-EXT-1")
}

fn commands_with_uids(line: &Line) -> Vec<String> {
    let mut heard = line.heard();
    heard.retain(|command| command.starts_with("UID"));
    heard
}

#[tokio::test]
async fn commands_run_once_under_their_uid_validity() {
    let (mut session, line) = server().session().await;

    for (name, result) in call_all(&mut session, OLD).await {
        assert_eq!(result, Ok(()), "{name}");
    }

    assert_eq!(
        line.heard(),
        [
            r#"SELECT "INBOX""#,
            r#"UID COPY 5 "Archive""#,
            r"UID STORE 5 +FLAGS.SILENT (\Deleted)",
            "UID EXPUNGE 5",
            r#"UID MOVE 5 "Archive""#,
            r"UID STORE 5 +FLAGS.SILENT (\Seen)",
            r#"UID STORE 5 +X-GM-LABELS ("Work")"#,
            r#"EXAMINE "INBOX""#,
            "UID FETCH 5 (UID FLAGS)",
            "UID FETCH 5 (UID BODY.PEEK[1]<0.100>)",
            "UID SEARCH ALL",
        ]
    );
}

#[tokio::test]
async fn no_command_reaches_a_mailbox_that_was_rebuilt() {
    let rebuilt = selected(NEW);
    let (mut session, line) = server()
        .on("SELECT", &[&rebuilt])
        .on("EXAMINE", &[&rebuilt])
        .session()
        .await;

    for (name, result) in call_all(&mut session, OLD).await {
        assert_eq!(
            result,
            Err(MailError::MailboxMissing {
                account_id: account(),
                path: "INBOX".into()
            }),
            "{name}"
        );
    }

    assert_eq!(commands_with_uids(&line), Vec::<String>::new());
}

/// The caller may know of the rebuild from a `STATUS` while the selection is still the old one.
#[tokio::test]
async fn an_older_selection_is_made_again() {
    let (mut session, line) = server()
        .on("EXAMINE", &[&selected(OLD), &selected(NEW)])
        .session()
        .await;
    let all = MailboxSearch::All;

    assert_eq!(session.search("INBOX", OLD, &all).await, Ok(vec![]));
    assert_eq!(session.search("INBOX", NEW, &all).await, Ok(vec![]));

    assert_eq!(
        line.heard(),
        [
            r#"EXAMINE "INBOX""#,
            "UID SEARCH ALL",
            r#"EXAMINE "INBOX""#,
            "UID SEARCH ALL"
        ]
    );
}

/// It asks whether a message is there at all, under whatever number.
#[tokio::test]
async fn looking_for_a_message_needs_no_uid_validity() {
    let (mut session, line) = Server::new(PLAIN)
        .on(
            "UID SEARCH",
            &["* SEARCH 9\r\n$ OK\r\n", "* SEARCH\r\n$ OK\r\n"],
        )
        .session()
        .await;
    let search = MailboxSearch::Header {
        name: "Message-ID".into(),
        value: "<a@example.com>".into(),
    };

    assert_eq!(session.has_message("Sent", &search).await, Ok(true));
    assert_eq!(session.has_message("Sent", &search).await, Ok(false));
    assert_eq!(
        line.heard()[1],
        r#"UID SEARCH HEADER "Message-ID" "<a@example.com>""#
    );
}

/// A refused search is no empty one: a message looked for before sending it again would seem
/// not to be there.
#[tokio::test]
async fn a_refused_search_finds_nothing_out() {
    for answer in ["$ NO\r\n", "$ BAD\r\n", "* SEARCH 5 x\r\n$ OK\r\n", HANG_UP] {
        let (mut session, _) = Server::new(PLAIN)
            .on("UID SEARCH", &[answer])
            .session()
            .await;

        assert!(
            session
                .has_message("Sent", &MailboxSearch::All)
                .await
                .is_err()
        );
    }
}

/// A server may refuse to open a mailbox that is there.
#[tokio::test]
async fn a_mailbox_counts_as_gone_only_when_it_is_not_listed() {
    let refusing = |listed: &str| {
        Server::new(PLAIN)
            .on("EXAMINE", &["$ NO try later\r\n"])
            .on("LIST", &[listed])
    };
    let all = MailboxSearch::All;

    let (mut session, _) = refusing("$ OK\r\n").session().await;
    assert!(matches!(
        session.search("Work", OLD, &all).await,
        Err(MailError::MailboxMissing { .. })
    ));

    let (mut session, _) = refusing("* LIST () \"/\" Work\r\n$ OK\r\n").session().await;
    assert!(matches!(
        session.search("Work", OLD, &all).await,
        Err(MailError::Protocol { .. })
    ));
}
