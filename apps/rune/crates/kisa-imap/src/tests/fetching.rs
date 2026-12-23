use kisa_mail::errors::MailError;
use kisa_mail::session::{
    EnvelopeAddress, FetchFields, FetchedMessage, HeaderFields, ImapSession as _, UidSelection,
};

use super::server::{PLAIN, Server, VALIDITY};

const GMAIL: &str = "IMAP4rev1 AUTH=PLAIN X-GM-EXT-1";

fn flags() -> FetchFields {
    FetchFields {
        flags: true,
        ..FetchFields::default()
    }
}

fn labels() -> FetchFields {
    FetchFields {
        gmail: true,
        ..FetchFields::default()
    }
}

/// Fetches messages 5 to 8.
async fn fetch(
    server: Server,
    fields: &FetchFields,
) -> (Result<Vec<FetchedMessage>, MailError>, Vec<String>) {
    let (mut session, line) = server.session().await;
    let selection = UidSelection::Uids(vec![5, 6, 7, 8]);
    let fetched = session
        .fetch("INBOX", VALIDITY, &selection, fields, Some(40))
        .await;

    (fetched, line.heard())
}

async fn fetch_all(capabilities: &str, fields: &FetchFields, answer: &str) -> Vec<FetchedMessage> {
    let server = Server::new(capabilities).on("UID FETCH", &[answer]);

    fetch(server, fields).await.0.expect("the fetch works")
}

#[tokio::test]
async fn a_message_is_read_whole() {
    let fields = FetchFields {
        envelope: true,
        flags: true,
        gmail: true,
        headers: HeaderFields::Named(vec!["References".into()]),
        internal_date: true,
        sections: vec!["1".into()],
        size: true,
        structure: true,
    };
    let answer = concat!(
        "* 1 FETCH (UID 5 FLAGS (\\Seen Forwarded) RFC822.SIZE 4000 MODSEQ (88)",
        " INTERNALDATE \"17-Jul-2026 02:44:25 -0700\"",
        " X-GM-MSGID 1278455344230334865 X-GM-THRID 1266894439832287888",
        " X-GM-LABELS (\\Inbox \"Entw&APw-rfe\" {7}\r\nA \"B\" C)",
        " ENVELOPE (\"Fri, 17 Jul 2026 09:44:20 +0000\" \"=?utf-8?q?Caf=C3=A9?=\"",
        " ((\"Ada\" NIL \"ada\" \"example.com\")) NIL NIL",
        " ((NIL NIL \"undisclosed-recipients\" NIL)) NIL NIL",
        " \"<a@example.com>\" \" <b@example.com> \")",
        " BODYSTRUCTURE ((\"TEXT\" \"PLAIN\" (\"CHARSET\" \"utf-8\") NIL NIL \"7BIT\" 12 1 NIL NIL NIL)",
        "(\"APPLICATION\" \"PDF\" (\"NAME\" \"x\") NIL NIL \"BASE64\" 900 NIL",
        " (\"ATTACHMENT\" (\"FILENAME*0*\" \"utf-8''na%C3%AFve\" \"FILENAME*1\" \".pdf\")) NIL)",
        " \"MIXED\" (\"BOUNDARY\" \"b\") NIL NIL)",
        " BODY[HEADER.FIELDS (References)] {4}\r\n\r\n\r\n BODY[1] {5}\r\nhello)\r\n$ OK\r\n",
    );
    let server =
        Server::new("IMAP4rev1 AUTH=PLAIN X-GM-EXT-1 CONDSTORE").on("UID FETCH", &[answer]);
    let (messages, heard) = fetch(server, &fields).await;
    let messages = messages.expect("the fetch works");

    assert_eq!(
        heard[1],
        "UID FETCH 5:8 (UID FLAGS BODYSTRUCTURE ENVELOPE INTERNALDATE RFC822.SIZE \
         X-GM-MSGID X-GM-THRID X-GM-LABELS MODSEQ BODY.PEEK[HEADER.FIELDS (References)] \
         BODY.PEEK[1]) (CHANGEDSINCE 40)"
    );
    let [message] = messages.as_slice() else {
        panic!("one message was sent");
    };
    assert_eq!(message.uid, 5);
    assert_eq!(message.flags, ["\\Seen", "Forwarded"]);
    assert_eq!(message.size, Some(4000));
    assert_eq!(message.modseq, Some(88));
    assert_eq!(message.internal_date, Some(1_784_281_465_000));
    assert_eq!(
        message.gmail_message_id.as_deref(),
        Some("1278455344230334865")
    );
    assert_eq!(
        message.gmail_thread_id.as_deref(),
        Some("1266894439832287888")
    );
    assert_eq!(
        message.gmail_labels.as_deref(),
        Some(["\\Inbox".to_owned(), "Entwürfe".into(), "A \"B\" C".into()].as_slice())
    );
    assert_eq!(message.headers.as_deref(), Some(b"\r\n\r\n".as_slice()));
    let sections = message.sections.as_ref().expect("a section was sent");
    assert_eq!(sections["1"], b"hello");

    let envelope = message.envelope.as_ref().expect("an envelope was sent");
    assert_eq!(envelope.date, Some(1_784_281_460_000));
    assert_eq!(envelope.subject.as_deref(), Some("Café"));
    assert_eq!(envelope.in_reply_to.as_deref(), Some("<a@example.com>"));
    assert_eq!(envelope.message_id.as_deref(), Some("<b@example.com>"));
    assert!(
        envelope.from
            == [EnvelopeAddress {
                address: Some("ada@example.com".into()),
                name: Some("Ada".into()),
            }]
    );
    // The name of a group, which is no address.
    assert!(
        envelope.to
            == [EnvelopeAddress {
                address: None,
                name: Some("undisclosed-recipients".into()),
            }]
    );

    let structure = message.structure.as_ref().expect("a structure was sent");
    assert_eq!(structure.mime_type, "multipart/mixed");
    assert_eq!(structure.part, None);
    let [text, file] = structure.child_nodes.as_slice() else {
        panic!("two parts were sent");
    };
    assert_eq!((text.part.as_deref(), text.size), (Some("1"), Some(12)));
    assert_eq!(text.parameters["charset"], "utf-8");
    assert_eq!(file.part.as_deref(), Some("2"));
    assert_eq!(file.encoding.as_deref(), Some("base64"));
    assert_eq!(file.disposition.as_deref(), Some("attachment"));
    assert_eq!(file.disposition_parameters["filename"], "naïve.pdf");
}

/// Saved as empty, missing flags would mark mail unread, and missing labels take it out of
/// every one.
#[tokio::test]
async fn mail_without_the_flags_or_labels_asked_for_is_not_taken() {
    for (fields, items) in [
        (flags(), "UID 5"),
        (flags(), "UID 5 FLAGS NIL"),
        (flags(), "UID 5 FLAGS (\\Seen (x))"),
        (labels(), "UID 5 X-GM-MSGID 1"),
        (labels(), "UID 5 X-GM-LABELS NIL"),
    ] {
        let answer = format!("* 1 FETCH ({items})\r\n$ OK\r\n");
        let server = Server::new(GMAIL).on("UID FETCH", &[&answer]);
        let (fetched, _) = fetch(server, &fields).await;

        assert!(
            matches!(fetched, Err(MailError::Protocol { .. })),
            "{items}"
        );
    }

    let none = fetch_all(GMAIL, &flags(), "* 1 FETCH (UID 5 FLAGS ())\r\n$ OK\r\n").await;
    assert_eq!(none[0].flags, Vec::<String>::new());
}

/// Another program can change flags in the middle of a fetch, and the server says so at once.
#[tokio::test]
async fn mail_nobody_asked_for_is_left_out_and_split_mail_joined() {
    let messages = fetch_all(
        PLAIN,
        &flags(),
        "* 3 FETCH (UID 7 FLAGS (\\Seen))\r\n\
         * 1 FETCH (FLAGS (\\Deleted))\r\n\
         * 9 FETCH (UID 90 FLAGS (\\Deleted))\r\n\
         * 5 EXISTS\r\n* OK [ALERT] hello\r\n* 1 EXPUNGE\r\n\
         * 1 FETCH (UID 5 FLAGS ())\r\n\
         * 1 FETCH (UID 5 FLAGS (\\Flagged) MODSEQ (9))\r\n$ OK\r\n",
    )
    .await;
    let seen: Vec<_> = messages
        .iter()
        .map(|message| (message.uid, message.flags.join(" "), message.modseq))
        .collect();

    assert_eq!(
        seen,
        [(5, "\\Flagged".into(), Some(9)), (7, "\\Seen".into(), None)]
    );
}

/// Exchange answers for what is still there and then says `NO`. Any other refusal means that
/// the rest is missing, and taken for the whole it would be skipped for good.
#[tokio::test]
async fn a_fetch_cut_short_is_no_whole_one() {
    let answered = "* 1 FETCH (UID 5 FLAGS ())\r\n";
    let gone = "$ NO Some of the requested messages no longer exist.\r\n";

    let messages = fetch_all(PLAIN, &flags(), &format!("{answered}{gone}")).await;
    assert_eq!(messages.len(), 1);

    for ending in ["$ NO\r\n", "$ BAD\r\n", "$ NO [LIMIT]\r\n", "* BYE\r\n"] {
        let server = Server::new(PLAIN).on("UID FETCH", &[&format!("{answered}{ending}")]);
        assert!(fetch(server, &flags()).await.0.is_err());
    }
}

/// One message that cannot be read must not keep the others from being shown.
#[tokio::test]
async fn a_message_built_to_be_unreadable_does_not_hide_others() {
    let deep = format!("{}{}", "(".repeat(5000), ")".repeat(5000));
    let fields = FetchFields {
        flags: true,
        structure: true,
        ..FetchFields::default()
    };
    let answer = format!(
        "* 1 FETCH (UID 5 FLAGS (\\Seen) BODYSTRUCTURE {deep})\r\n\
         * 2 FETCH (UID 6 FLAGS () ENVELOPE (\"half\r\n\
         * 3 FETCH (UID 7 FLAGS () BODYSTRUCTURE \
         (\"TEXT\" \"PLAIN\" NIL NIL NIL \"7BIT\" 1 1))\r\n$ OK\r\n"
    );
    let messages = fetch_all(PLAIN, &fields, &answer).await;
    let read: Vec<_> = messages
        .iter()
        .map(|message| (message.uid, message.structure.is_some()))
        .collect();

    assert_eq!(read, [(5, false), (7, true)]);
}

#[tokio::test]
async fn a_section_is_cut_at_the_size_asked_for() {
    let section = async |answer: &str| {
        let answer = format!("{answer}$ OK\r\n");
        let (mut session, _) = Server::new(PLAIN)
            .on("UID FETCH", &[&answer])
            .session()
            .await;
        session
            .fetch_section("INBOX", VALIDITY, 5, "2.1", 4)
            .await
            .expect("the fetch works")
    };

    assert_eq!(
        section("* 1 FETCH (UID 5 BODY[2.1]<0> {4}\r\n\0) \n)\r\n").await,
        Some(b"\0) \n".to_vec())
    );
    // More than was asked for.
    assert_eq!(
        section("* 1 FETCH (UID 5 BODY[2.1]<0> \"123456\")\r\n").await,
        Some(b"1234".to_vec())
    );
    assert_eq!(
        section("* 1 FETCH (UID 5 BODY[2.1]<0> NIL)\r\n").await,
        None
    );
    assert_eq!(
        section("* 1 FETCH (UID 6 BODY[2.1] \"no\")\r\n").await,
        None
    );
    assert_eq!(section("* 1 FETCH (UID 5 BODY[2] \"no\")\r\n").await, None);
    assert_eq!(section("").await, None);
}
