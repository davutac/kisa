//! The mail demo mode shows. A message the servers describe wrongly fails here, not on screen.

use std::collections::BTreeSet;

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use kisa_contracts::AccountProvider::{self, Gmail, Icloud, Imap, Outlook};
use kisa_demo::Demo;
use kisa_demo::server::Message;
use kisa_mail::headers::parse_header_block;
use kisa_mail::ids::{SystemLabel, user_label_id};
use kisa_mail::labels::{delete_label, rename_label};
use kisa_mail::mutations::ThreadAction;
use kisa_mail::session::{FetchFields, HeaderFields, ImapSession, MailboxSearch};
use kisa_mail::store::{DialectKind, MessageHeader};
use kisa_mail::sync::DriftMemory;
use kisa_text::body_code::{find_body_code, read_body_code};
use kisa_text::html_text::to_index_text;
use kisa_text::otp::read_otp_token;
use kisa_text::preview::to_snippet;

use crate::memory_store::BodyState;
use crate::support::{Account, Conversation, NOW, composed, without_reply_mark};

/// The Message-IDs of what a demo server holds, whichever mailboxes hold it.
fn held_messages(account: &Account) -> BTreeSet<String> {
    let fields = FetchFields {
        envelope: true,
        ..FetchFields::default()
    };

    account
        .server
        .snapshot(&fields)
        .into_iter()
        .flat_map(|held| held.messages)
        .filter_map(|message| message.envelope?.message_id)
        .collect()
}

/// The headers a demo server answers with for one message.
fn headers_of(demo: &Demo, provider: AccountProvider, message_id: &str) -> Vec<MessageHeader> {
    let fields = FetchFields {
        envelope: true,
        headers: HeaderFields::All,
        ..FetchFields::default()
    };
    let block = Account::unread(demo, provider)
        .server
        .snapshot(&fields)
        .into_iter()
        .flat_map(|held| held.messages)
        .find(|message| {
            let envelope = message.envelope.as_ref();
            let held = envelope.and_then(|envelope| envelope.message_id.as_deref());
            held == Some(&format!("<{message_id}>"))
        })
        .and_then(|message| message.headers)
        .expect("the server holds the message");

    parse_header_block(&block).headers
}

fn text_of(conversation: &Conversation) -> String {
    let latest = conversation.latest();

    match (&latest.html, &latest.text) {
        (Some(html), _) => to_index_text(html),
        (None, text) => text.clone().unwrap_or_default(),
    }
}

#[test]
fn has_one_account_on_each_provider() {
    let demo = Demo::start(NOW);
    let accounts: Vec<_> = demo
        .accounts
        .iter()
        .map(|account| (account.account.provider, account.account.dialect))
        .collect();

    assert_eq!(
        accounts,
        [
            (Imap, DialectKind::Generic),
            (Gmail, DialectKind::Gmail),
            (Icloud, DialectKind::Generic),
            (Outlook, DialectKind::Generic),
        ]
    );
}

#[tokio::test]
async fn caches_every_message_of_every_account_with_its_body() {
    let demo = Demo::start(NOW);
    let mut conversations = 0;

    for provider in AccountProvider::ALL {
        let account = Account::connected(&demo, *provider).await;
        let messages = account.messages();

        assert_eq!(messages.len(), held_messages(&account).len());
        assert!(messages.iter().all(|one| one.body == BodyState::Ready));

        // No two conversations were threaded together, and none was split.
        for conversation in account.conversations() {
            let subjects: BTreeSet<_> = conversation
                .messages
                .iter()
                .map(|message| without_reply_mark(&message.metadata.subject))
                .collect();
            assert_eq!(subjects.len(), 1, "{subjects:?}");
            conversations += 1;
        }
    }

    assert_eq!(conversations, 45);
}

#[tokio::test]
async fn threads_replies_and_files_mail_where_the_folders_say() {
    let work = Account::connected(&Demo::start(NOW), Imap).await;

    let rebrand = work.conversation("Rebrand: round two feedback");
    assert_eq!(rebrand.row.message_count, 4);
    assert!(rebrand.row.is_unread);
    assert!(rebrand.places().is_in_inbox && rebrand.places().is_in_sent);
    assert!(rebrand.labels().contains(&"u:Clients/Harbor Coffee"));

    let award = work.conversation("You have been selected for a design award");
    assert!(!award.places().is_in_inbox && award.places().is_in_spam);

    let lunch = work.conversation("Your lunch order is on its way");
    assert!(!lunch.places().is_in_inbox && lunch.places().is_in_trash);

    let proposal = work.conversation("Proposal: Tidewater spring campaign");
    assert!(!proposal.places().is_in_inbox && proposal.places().is_in_sent);

    let contract = work.conversation("Contract for the spring campaign");
    assert!(to_snippet(&text_of(&contract)).contains("Legal has approved the statement of work"));
}

#[tokio::test]
async fn dates_mail_back_from_the_moment_the_demo_starts() {
    let work = Account::connected(&Demo::start(NOW), Imap).await;
    let newest = work.conversation("Rebrand: round two feedback");
    let metadata = &newest.latest().metadata;

    assert_eq!(metadata.received_at, NOW - 6 * 60_000);
    assert_eq!(metadata.sent_at, Some(NOW - 6 * 60_000));
}

#[tokio::test]
async fn serves_an_attachments_bytes_under_the_part_the_cache_lists() {
    let mut work = Account::connected(&Demo::start(NOW), Imap).await;
    let contract = work.conversation("Contract for the spring campaign");
    let structure = contract.latest().structure.clone().expect("it was read");
    let [attachment] = &structure.attachments[..] else {
        panic!("the contract has one attachment");
    };

    assert_eq!(attachment.filename, "Tidewater-Spring-Campaign-SOW.pdf");

    let copy = work
        .store
        .copies(&work.id)
        .into_iter()
        .find(|copy| {
            copy.path == "INBOX"
                && copy.location.message_id == contract.latest().metadata.message_id
        })
        .expect("the contract is in the Inbox");
    let bytes = work
        .session
        .fetch_section(
            &copy.path,
            copy.uid_validity,
            copy.location.uid,
            &attachment.section,
            u64::MAX,
        )
        .await
        .expect("the server answers")
        .expect("the part is there");
    let encoded: String = String::from_utf8(bytes)
        .expect("base64 is text")
        .split_whitespace()
        .collect();
    let file = BASE64_STANDARD.decode(encoded).expect("base64");

    assert!(file.starts_with(b"%PDF-1.4") && file.ends_with(b"%%EOF\n"));
}

#[tokio::test]
async fn takes_the_changes_a_user_makes_as_a_mail_server_does() {
    let mut work = Account::connected(&Demo::start(NOW), Imap).await;
    let subject = "Podcast interview next month?";
    let thread = work.conversation(subject).id;

    work.set_label(&thread, SystemLabel::Inbox, false).await;
    assert!(!work.conversation(subject).places().is_in_inbox);

    work.act(&thread, ThreadAction::Trash).await;
    assert!(work.conversation(subject).places().is_in_trash);

    // A restore puts mail back where Trash took it from, which was Archive.
    work.act(&thread, ThreadAction::MoveToInbox).await;
    let restored = work.conversation(subject).places();
    assert!(!restored.is_in_inbox && !restored.is_in_trash);

    work.set_label(&thread, SystemLabel::Inbox, true).await;
    work.act(&thread, ThreadAction::SetRead { read: false })
        .await;
    work.set_label(&thread, user_label_id("Hiring"), true).await;
    let changed = work.conversation(subject);
    assert!(changed.places().is_in_inbox && !changed.places().is_in_trash);
    assert!(changed.row.is_unread);
    assert!(changed.labels().contains(&"u:Hiring"));

    // A full pass finds the server as the cache already has it.
    let before = work.store.threads(&work.id);
    work.sync_all().await.expect("the account syncs");
    assert_eq!(work.store.threads(&work.id), before);
}

/// The background pass holds the cache against the server's counts and repairs a difference.
/// Counts that were off by one here would have it repair the demo mailbox on every poll.
#[tokio::test]
async fn gives_the_background_pass_nothing_to_repair() {
    let demo = Demo::start(NOW);

    for provider in AccountProvider::ALL {
        let mut account = Account::connected(&demo, *provider).await;
        let mut drift = DriftMemory::default();
        let before = (
            account.store.threads(&account.id),
            account.store.copies(&account.id),
        );

        account.pass_checking(&mut drift).await;
        account.pass_checking(&mut drift).await;

        assert_eq!(drift, DriftMemory::default(), "{provider:?}");
        assert_eq!(
            (
                account.store.threads(&account.id),
                account.store.copies(&account.id)
            ),
            before
        );
    }
}

#[tokio::test]
async fn renames_and_deletes_folders_without_losing_their_mail() {
    let mut work = Account::connected(&Demo::start(NOW), Imap).await;
    let count = work.conversations().len();

    rename_label(&mut work.scope(), &user_label_id("Hiring"), "People")
        .await
        .expect("the folder is renamed");
    let application = work.conversation("Application: senior brand designer");
    assert!(application.labels().contains(&"u:People"));

    // A deleted folder's mail moves to Archive first, so none of it is lost.
    delete_label(&mut work.scope(), &user_label_id("Receipts"))
        .await
        .expect("the folder is deleted");
    let receipt = work.conversation("Receipt for Fernhill Studio, November");
    assert!(!receipt.places().is_in_trash);
    assert_eq!(receipt.row.message_count, 1);

    let before = work.store.threads(&work.id);
    work.sync_all().await.expect("the account syncs");
    assert_eq!(work.store.threads(&work.id), before);
    assert_eq!(before.len(), count);
}

#[tokio::test]
async fn files_a_reply_kisa_appends_to_sent_in_its_conversation_with_its_text() {
    let mut work = Account::connected(&Demo::start(NOW), Imap).await;
    let subject = "Contract for the spring campaign";
    let count = work.conversations().len();
    let original = work.conversation(subject).latest().metadata.clone();
    let reply_subject = format!("Re: {subject} — für Zoë");
    let text = "Countersigned — Zoë has the copy ✓";
    let reply = composed(
        "reply-1@fernhill.example",
        &reply_subject,
        &[original.rfc822_message_id.as_deref().expect("an id")],
        text,
    );

    // What the engine asks before it files a Sent copy, so a retry of the send never leaves two.
    let filed = MailboxSearch::Header {
        name: "Message-ID".to_owned(),
        value: "<reply-1@fernhill.example>".to_owned(),
    };
    assert_eq!(work.session.has_message("Sent", &filed).await, Ok(false));
    work.session
        .append("Sent", &reply, &["\\Seen".to_owned()])
        .await
        .expect("the server takes the copy");
    assert_eq!(work.session.has_message("Sent", &filed).await, Ok(true));

    work.sync_all().await.expect("the account syncs");
    let conversation = work.conversation(subject);
    assert!(conversation.places().is_in_sent);
    assert_eq!(conversation.row.message_count, 2);
    assert_eq!(work.conversations().len(), count);

    let sent = conversation.latest();
    assert_eq!(sent.metadata.subject, reply_subject);
    assert_eq!(sent.text.as_deref(), Some(text));
    assert_eq!(
        sent.metadata.to,
        ["priya@tidewater.example", "zoe@tidewater.example"]
    );

    let envelope = Message::parse(&reply).envelope;
    let names: Vec<_> = envelope.to.iter().map(|one| one.name.as_deref()).collect();
    assert_eq!(names, [Some("Raman, Priya"), Some("Zoë")]);
}

#[tokio::test]
async fn offers_the_latest_of_three_sign_in_codes_at_the_top_of_the_inbox() {
    let demo = Demo::start(NOW);
    let mut inbox = Vec::new();

    for provider in AccountProvider::ALL {
        let account = Account::connected(&demo, *provider).await;
        let listed = account.conversations().into_iter();
        inbox.extend(
            listed
                .filter(|one| one.places().is_in_inbox)
                .map(|one| (*provider, one)),
        );
    }

    inbox.sort_by_key(|(_, one)| -one.latest().metadata.received_at);
    let (provider, first) = &inbox[0];
    let id = first.latest().metadata.rfc822_message_id.as_deref();
    let headers = headers_of(&demo, *provider, id.expect("an id"));
    let token = read_otp_token(
        headers
            .iter()
            .map(|header| (header.name.as_str(), header.value.as_str())),
    );

    assert_eq!(*provider, Gmail);
    assert_eq!(
        without_reply_mark(&first.latest().metadata.subject),
        "Your Nordwind Air sign-in code"
    );
    assert_eq!(first.row.message_count, 3);
    assert!(first.row.is_unread);
    assert_eq!(token.expect("a code").expose(), "042817");

    let (provider, body_only) = &inbox[1];
    let subject = &body_only.latest().metadata.subject;
    let text = text_of(body_only);
    let code = find_body_code(subject, &text, body_only.latest().html.as_deref())
        .and_then(|offset| read_body_code(&text, offset));

    assert_eq!(*provider, Icloud);
    assert_eq!(subject, "Anmeldung bei Fjordrad");
    assert_eq!(code.expect("a code").expose(), "073946");
}

#[tokio::test]
async fn reads_the_gmail_account_as_gmail_keeps_it() {
    let gmail = Account::connected(&Demo::start(NOW), Gmail).await;

    let trip = gmail.conversation("Your trip to Lisbon is confirmed");
    assert!(trip.places().is_in_inbox && !trip.places().is_in_spam);
    for label in ["IMPORTANT", "STARRED", "u:Travel"] {
        assert!(trip.labels().contains(&label), "{label}");
    }

    let receipt = gmail.conversation("Receipt from Kettle Books");
    assert!(!receipt.places().is_in_inbox);
    assert_eq!(receipt.labels(), ["u:Receipts"]);

    let hike = gmail.conversation("Photos from the hike");
    assert!(hike.places().is_in_inbox && hike.places().is_in_sent);
    assert_eq!(hike.row.message_count, 3);

    let parcel = gmail.conversation("Action needed: your parcel is waiting");
    assert!(!parcel.places().is_in_inbox && parcel.places().is_in_spam);

    // One copy of each message, wherever it is.
    assert_eq!(gmail.store.copies(&gmail.id).len(), gmail.messages().len());
}

#[tokio::test]
async fn takes_changes_to_the_gmail_account_as_gmail_does() {
    let mut gmail = Account::connected(&Demo::start(NOW), Gmail).await;
    let subject = "Book club: the November pick";
    let thread = gmail.conversation(subject).id;

    gmail.set_label(&thread, SystemLabel::Inbox, false).await;
    gmail
        .set_label(&thread, user_label_id("Travel"), true)
        .await;
    let labelled = gmail.conversation(subject);
    assert!(!labelled.places().is_in_inbox && labelled.places().is_in_sent);
    assert_eq!(labelled.labels(), ["SENT", "u:Travel"]);

    gmail.act(&thread, ThreadAction::Trash).await;
    assert!(gmail.conversation(subject).places().is_in_trash);

    gmail.act(&thread, ThreadAction::MoveToInbox).await;
    let restored = gmail.conversation(subject);
    assert!(restored.places().is_in_inbox && !restored.places().is_in_trash);
    assert_eq!(restored.row.message_count, 2);

    delete_label(&mut gmail.scope(), &user_label_id("Travel"))
        .await
        .expect("the label is deleted");
    assert!(!gmail.conversation(subject).labels().contains(&"u:Travel"));

    let before = gmail.store.threads(&gmail.id);
    gmail.sync_all().await.expect("the account syncs");
    assert_eq!(gmail.store.threads(&gmail.id), before);
}

/// Gmail and Outlook keep what their SMTP server accepted. For the others the engine appends the
/// copy itself, so the server must not add a second.
#[tokio::test]
async fn keeps_a_copy_of_sent_mail_only_where_the_provider_files_it() {
    for (provider, files, subject) in [
        (Gmail, 1, "Photos from the hike"),
        (Outlook, 1, "Papers for the tax return"),
        (Icloud, 0, "Pappa turns 70: the plan"),
        (Imap, 0, "Quick question about the logo files"),
    ] {
        let mut account = Account::connected(&Demo::start(NOW), provider).await;
        let before = account.conversation(subject);
        let conversations = account.conversations().len();
        let earlier: Vec<_> = before
            .messages
            .iter()
            .filter_map(|message| message.metadata.rfc822_message_id.as_deref())
            .collect();
        let reply = composed(
            "sent-1@kisa.example",
            &format!("Re: {subject}"),
            &earlier,
            "Sounds good.",
        );

        account.server.accept_sent(&reply);
        account.sync_all().await.expect("the account syncs");

        let after = account.conversation(subject);
        assert!(after.places().is_in_sent, "{provider:?}");
        assert_eq!(
            after.row.message_count,
            before.row.message_count + files,
            "{provider:?}"
        );
        // The copy joined its conversation, and started no new one.
        assert_eq!(account.conversations().len(), conversations);
        let mut messages = account.messages().into_iter();
        assert!(messages.all(|message| message.body == BodyState::Ready));
    }
}

/// Nothing in the sample may reach out to a real server or name a real address.
#[tokio::test]
async fn refers_to_no_real_address_and_no_remote_picture() {
    let demo = Demo::start(NOW);

    for provider in AccountProvider::ALL {
        let account = Account::connected(&demo, *provider).await;

        for message in account.messages() {
            let html = message.html.unwrap_or_default();
            assert!(!html.contains("<img") && !html.contains("url("));

            for after in html.split("://").skip(1) {
                let host = after.split(['/', '"', '\'', '<', ' ']).next();
                assert!(host.is_some_and(|host| host.ends_with(".example")));
            }
        }

        let all_headers = FetchFields {
            headers: HeaderFields::All,
            ..FetchFields::default()
        };
        for held in account.server.snapshot(&all_headers) {
            for message in held.messages {
                let block = String::from_utf8(message.headers.expect("they were asked for"));
                let block = block.expect("sample headers are ASCII");
                for part in block.split('@').skip(1) {
                    let domain = part.split(['>', ' ', '"', '\r', ',']).next();
                    assert!(domain.is_some_and(|domain| domain.ends_with(".example")));
                }
            }
        }
    }
}
