//! Which mailboxes hold an account's mail, and what labels and ids its messages get. A mistake
//! here hides mail, or shows one message as two.

use kisa_mail::dialects::{DialectKind, UserLabel};
use kisa_mail::ids::{LabelId, MailboxRole};
use kisa_mail::session::{EnvelopeAddress, FetchedMessage, ImapMailbox, MessageEnvelope};

fn mailbox(path: &str, special_use: Option<&str>) -> ImapMailbox {
    ImapMailbox {
        delimiter: "/".into(),
        flags: Vec::new(),
        path: path.into(),
        role: MailboxRole::of(path, special_use),
        selectable: true,
    }
}

fn unselectable(mailbox: ImapMailbox) -> ImapMailbox {
    ImapMailbox {
        selectable: false,
        ..mailbox
    }
}

fn message(flags: &[&str]) -> FetchedMessage {
    FetchedMessage {
        flags: strings(flags),
        uid: 1,
        ..FetchedMessage::default()
    }
}

fn enveloped(envelope: MessageEnvelope) -> FetchedMessage {
    FetchedMessage {
        envelope: Some(MessageEnvelope {
            from: vec![EnvelopeAddress {
                address: Some("Ann@Example.com".into()),
                name: Some("Ann".into()),
            }],
            ..envelope
        }),
        ..message(&["\\Seen"])
    }
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|&item| item.to_owned()).collect()
}

fn names(labels: &[LabelId]) -> Vec<&str> {
    labels.iter().map(LabelId::as_str).collect()
}

fn label(id: &str, name: &str, path: &str) -> UserLabel {
    UserLabel {
        id: LabelId::new(id).expect("an id"),
        name: name.into(),
        path: path.into(),
    }
}

fn gmail_mailboxes() -> Vec<ImapMailbox> {
    vec![
        mailbox("INBOX", None),
        unselectable(mailbox("[Google Mail]", None)),
        mailbox("[Google Mail]/Alle Nachrichten", Some("\\All")),
        mailbox("[Google Mail]/Spam", Some("\\Junk")),
        mailbox("[Google Mail]/Papierkorb", Some("\\Trash")),
        mailbox("[Google Mail]/Gesendet", Some("\\Sent")),
        mailbox("[Google Mail]/Markiert", None),
        mailbox("Work", None),
        mailbox("Work/Clients", None),
    ]
}

fn icloud_mailboxes() -> Vec<ImapMailbox> {
    vec![
        mailbox("INBOX", None),
        mailbox("Sent Messages", Some("\\Sent")),
        mailbox("Junk", Some("\\Junk")),
        mailbox("Deleted Messages", Some("\\Trash")),
        mailbox("Archive", Some("\\Archive")),
        mailbox("Receipts", None),
        unselectable(mailbox("Parent", None)),
    ]
}

#[test]
fn gmail_reads_all_mail_spam_and_trash_whatever_their_localized_names() {
    let mailboxes = gmail_mailboxes();
    let roles: Vec<_> = DialectKind::Gmail
        .synced_mailboxes(&mailboxes)
        .into_iter()
        .map(|mailbox| mailbox.role)
        .collect();

    assert_eq!(
        roles,
        [MailboxRole::All, MailboxRole::Junk, MailboxRole::Trash]
    );
}

#[test]
fn gmail_labels_leave_out_everything_under_the_localized_system_container() {
    assert_eq!(
        DialectKind::Gmail.user_labels(&gmail_mailboxes()),
        [
            label("u:Work", "Work", "Work"),
            label("u:Work/Clients", "Work/Clients", "Work/Clients"),
        ]
    );
}

#[test]
fn gmail_ids_are_its_own() {
    let identify = |message_id: Option<&str>, thread_id: Option<&str>| {
        DialectKind::Gmail.identify(&FetchedMessage {
            gmail_message_id: message_id.map(str::to_owned),
            gmail_thread_id: thread_id.map(str::to_owned),
            ..message(&["\\Seen"])
        })
    };
    let identity = identify(Some("1784930285839275621"), Some("1784930285839275600"))
        .expect("both ids were sent");

    assert_eq!(identity.message_id.as_str(), "1784930285839275621");
    assert_eq!(identity.thread_id.as_str(), "1784930285839275600");
    assert_eq!(identify(Some("12"), None), None);
    assert_eq!(identify(Some("x"), Some("1")), None);
}

#[test]
fn gmail_labels_come_from_labels_flags_and_the_spam_and_trash_mailboxes() {
    let mailboxes = gmail_mailboxes();
    let [_, _, all_mail, spam, trash, ..] = mailboxes.as_slice() else {
        panic!("the mailboxes are listed above");
    };
    let fetched = FetchedMessage {
        gmail_labels: Some(strings(&[
            "\\Inbox",
            "\\Important",
            "\\Muted",
            "Work/Clients",
            "UNREAD",
        ])),
        ..message(&["\\Flagged"])
    };
    let labels =
        |message: &FetchedMessage, mailbox| DialectKind::Gmail.location_labels(message, mailbox);

    assert_eq!(
        names(&labels(&fetched, all_mail)),
        [
            "UNREAD",
            "STARRED",
            "INBOX",
            "IMPORTANT",
            "u:Work/Clients",
            "u:UNREAD",
        ]
    );
    assert_eq!(names(&labels(&message(&["\\Seen"]), spam)), ["SPAM"]);
    assert_eq!(names(&labels(&message(&["\\Seen"]), trash)), ["TRASH"]);
}

/// Gmail lets a user hide All Mail from mail apps. The dialect reads the account's mail from there
/// alone, so without it the account would sync Spam and Trash and look done.
#[test]
fn a_gmail_account_without_an_all_mail_to_open_is_unreadable() {
    let mut mailboxes = gmail_mailboxes();
    assert_eq!(DialectKind::Gmail.unreadable(&mailboxes), None);

    let all_mail = mailboxes.remove(2);
    let reason = DialectKind::Gmail.unreadable(&mailboxes);
    assert!(reason.is_some_and(|reason| reason.contains("All Mail")));

    // Outside Gmail every folder is read, so no one folder's absence hides an account.
    assert_eq!(DialectKind::Generic.unreadable(&mailboxes), None);
    assert_eq!(DialectKind::Generic.unreadable(&[]), None);

    mailboxes.push(unselectable(all_mail));
    assert!(DialectKind::Gmail.unreadable(&mailboxes).is_some());
}

/// RFC 6154 expects both to be views: the mail they show lives in other folders, so a copy read
/// there would stand in for one that is not there.
#[test]
fn generic_accounts_leave_a_servers_views_of_mail_kept_elsewhere_alone() {
    let folders = icloud_mailboxes();
    let mut with_views = folders.clone();
    with_views.push(mailbox("virtual/All", Some("\\All")));
    with_views.push(mailbox("virtual/Flagged", Some("\\Flagged")));

    assert_eq!(
        DialectKind::Generic.synced_mailboxes(&with_views),
        DialectKind::Generic.synced_mailboxes(&folders)
    );
    assert_eq!(
        DialectKind::Generic.user_labels(&with_views),
        DialectKind::Generic.user_labels(&folders)
    );
}

#[test]
fn generic_accounts_read_every_selectable_folder_and_label_by_the_plain_ones() {
    let folders = icloud_mailboxes();
    assert_eq!(DialectKind::Generic.synced_mailboxes(&folders).len(), 6);
    assert_eq!(
        DialectKind::Generic.user_labels(&folders),
        [label("u:Receipts", "Receipts", "Receipts")]
    );

    let dotted = ImapMailbox {
        delimiter: ".".into(),
        ..mailbox("INBOX.Receipts.2024", None)
    };
    assert_eq!(
        DialectKind::Generic.user_labels(&[dotted]),
        [label(
            "u:INBOX/Receipts/2024",
            "INBOX/Receipts/2024",
            "INBOX.Receipts.2024"
        )]
    );
}

#[test]
fn a_generic_copy_is_labelled_by_its_folders_role() {
    let folders = icloud_mailboxes();
    let cases: [(&str, &[&str], &[&str]); 7] = [
        ("INBOX", &["\\Seen"], &["INBOX"]),
        ("INBOX", &[], &["UNREAD", "INBOX"]),
        ("Sent Messages", &["\\Seen"], &["SENT"]),
        ("Junk", &["\\Seen"], &["SPAM"]),
        ("Deleted Messages", &["\\Seen"], &["TRASH"]),
        ("Archive", &["\\Seen"], &[]),
        (
            "Receipts",
            &["\\Seen", "\\Flagged"],
            &["STARRED", "u:Receipts"],
        ),
    ];

    for (path, flags, expected) in cases {
        let folder = folders
            .iter()
            .find(|folder| folder.path == path)
            .expect("a listed folder");
        let labels = DialectKind::Generic.location_labels(&message(flags), folder);

        assert_eq!(names(&labels), expected, "{path} {flags:?}");
    }
}

#[test]
fn every_copy_of_a_generic_message_has_the_same_id() {
    let identify = |envelope: MessageEnvelope, uid| {
        DialectKind::Generic.identify(&FetchedMessage {
            size: Some(512),
            uid,
            ..enveloped(envelope)
        })
    };
    let named = MessageEnvelope {
        message_id: Some("<abc@x>".into()),
        ..MessageEnvelope::default()
    };
    let unnamed = MessageEnvelope {
        date: Some(1_700_000_000_000),
        subject: Some("Hi".into()),
        ..MessageEnvelope::default()
    };

    for envelope in [named, unnamed] {
        let first = identify(envelope.clone(), 1).expect("an id");
        assert_eq!(first.message_id.as_str(), first.thread_id.as_str());
        assert_eq!(identify(envelope, 99), Some(first));
    }

    assert_eq!(DialectKind::Generic.identify(&message(&["\\Seen"])), None);
}

#[test]
fn a_reply_and_its_original_share_a_thread_in_either_order() {
    let thread_of = |message_id: &str, in_reply_to: Option<&str>, headers: Option<&str>| {
        let message = FetchedMessage {
            headers: headers.map(|block| block.as_bytes().to_vec()),
            ..enveloped(MessageEnvelope {
                in_reply_to: in_reply_to.map(str::to_owned),
                message_id: Some(message_id.into()),
                ..MessageEnvelope::default()
            })
        };

        DialectKind::Generic
            .identify(&message)
            .expect("an id")
            .thread_id
    };
    let original = thread_of("<root@x>", None, None);

    assert_eq!(
        thread_of(
            "<reply@x>",
            Some("<mid@x>"),
            Some("References: <root@x>\r\n <mid@x>\r\n\r\n")
        ),
        original
    );
    assert_eq!(thread_of("<late@x>", Some("<root@x>"), None), original);
}
