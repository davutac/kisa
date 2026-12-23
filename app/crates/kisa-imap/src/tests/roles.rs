use kisa_mail::ids::MailboxRole;
use kisa_mail::session::{ImapMailbox, ImapSession as _};

use super::server::{PLAIN, Server};

const SPECIAL_USE: &str = "IMAP4rev1 AUTH=PLAIN SPECIAL-USE";

async fn list(capabilities: &str, lines: &[&str]) -> Vec<ImapMailbox> {
    let mut answer: String = lines
        .iter()
        .map(|line| format!("* LIST {line}\r\n"))
        .collect();
    answer.push_str("$ OK\r\n");
    let (mut session, _) = Server::new(capabilities)
        .on("LIST", &[&answer])
        .session()
        .await;

    session
        .list_mailboxes()
        .await
        .expect("the folders are listed")
}

fn roles(mailboxes: &[ImapMailbox]) -> Vec<(&str, MailboxRole)> {
    mailboxes
        .iter()
        .map(|mailbox| (mailbox.path.as_str(), mailbox.role))
        .collect()
}

/// iCloud. A Trash that is not recognized is synced like any folder, and deleting mail fails.
#[tokio::test]
async fn folders_go_by_their_names_on_a_server_that_does_not_say() {
    let mailboxes = list(
        PLAIN,
        &[
            r#"(\HasNoChildren) "/" "Sent Messages""#,
            r#"(\HasNoChildren) "/" "Deleted Messages""#,
            r#"(\HasNoChildren) "/" "Receipts""#,
            r#"(\HasNoChildren) "/" "Entw&APw-rfe""#,
            r#"(\HasNoChildren) "/" "inbox""#,
        ],
    )
    .await;

    assert_eq!(
        roles(&mailboxes),
        [
            ("INBOX", MailboxRole::Inbox),
            ("Sent Messages", MailboxRole::Sent),
            ("Entwürfe", MailboxRole::Drafts),
            ("Deleted Messages", MailboxRole::Trash),
            ("Receipts", MailboxRole::None),
        ]
    );
}

/// Gmail. A label the user called "Archive" is a label.
#[tokio::test]
async fn names_mean_nothing_on_a_server_that_says_what_folders_are_for() {
    let mailboxes = list(
        SPECIAL_USE,
        &[
            r#"(\HasNoChildren) "/" "Archive""#,
            r#"(\HasNoChildren \Important) "/" "[Gmail]/Important""#,
            r#"(\HasNoChildren \Trash) "/" "[Gmail]/Trash""#,
            r#"(\HasNoChildren \All) "/" "[Gmail]/All Mail""#,
            r#"(\HasChildren \Noselect) "/" "[Gmail]""#,
        ],
    )
    .await;
    let role = |path: &str| {
        let found = mailboxes.iter().find(|mailbox| mailbox.path == path);
        found.map(|mailbox| (mailbox.role, mailbox.selectable))
    };

    assert_eq!(role("Archive"), Some((MailboxRole::None, true)));
    assert_eq!(role("[Gmail]/Trash"), Some((MailboxRole::Trash, true)));
    assert_eq!(role("[Gmail]/All Mail"), Some((MailboxRole::All, true)));
    assert_eq!(role("[Gmail]"), Some((MailboxRole::None, false)));
    // As today: Kisa reads importance from the label on the message.
    assert_eq!(role("[Gmail]/Important"), Some((MailboxRole::None, true)));
}

/// Exchange is reported to send the attributes without announcing them.
#[tokio::test]
async fn an_attribute_beats_a_name() {
    let mailboxes = list(
        PLAIN,
        &[
            r#"() "/" "Sent""#,
            r#"(\Sent) "/" "Sent Items""#,
            r#"(\Junk) "/" "Junk-E-Mail""#,
        ],
    )
    .await;
    let role = |path: &str| {
        let found = mailboxes.iter().find(|mailbox| mailbox.path == path);
        found.map(|mailbox| mailbox.role)
    };

    assert_eq!(role("Sent"), Some(MailboxRole::None));
    assert_eq!(role("Sent Items"), Some(MailboxRole::Sent));
    assert_eq!(role("Junk-E-Mail"), Some(MailboxRole::Junk));
}

/// Two folders cannot both be the Trash: mail would be moved to one and looked for in the other.
#[tokio::test]
async fn a_role_goes_to_one_folder() {
    let mailboxes = list(
        PLAIN,
        &[
            r#"() "/" "Old/Trash""#,
            r#"() "/" "My Trash""#,
            r#"() "/" "Trash""#,
            r#"() "/" "Papierkorb""#,
        ],
    )
    .await;
    let trash = mailboxes
        .iter()
        .filter(|mailbox| mailbox.role == MailboxRole::Trash)
        .map(|mailbox| mailbox.path.as_str());

    assert_eq!(trash.collect::<Vec<_>>(), ["Papierkorb"]);
}

/// Courier keeps every mailbox below the Inbox, and refuses to make one elsewhere.
#[tokio::test]
async fn paths_get_the_prefix_of_the_accounts_own_mailboxes() {
    let (mut session, line) = Server::new("IMAP4rev1 AUTH=PLAIN NAMESPACE")
        .on(
            "NAMESPACE",
            &["* NAMESPACE ((\"INBOX.\" \".\")) NIL ((\"shared.\" \".\"))\r\n$ OK\r\n"],
        )
        .session()
        .await;

    for path in ["Work", "INBOX.Home", "inbox", "shared.team"] {
        let _ = session.status(path).await;
    }

    let heard = line.heard();
    let paths: Vec<&str> = heard
        .iter()
        .filter_map(|command| command.split('"').nth(1))
        .collect();
    assert_eq!(paths, ["INBOX.Work", "INBOX.Home", "INBOX", "shared.team"]);
}
