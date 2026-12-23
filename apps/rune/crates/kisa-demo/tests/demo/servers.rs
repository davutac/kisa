//! What a server tells its clients: news, sent copies, and mail of two accounts that looks alike.

use std::sync::Arc;
use std::time::Duration;

use kisa_contracts::AccountProvider;
use kisa_demo::server::{
    Command, Delivery, Failure, Folder, Message, ServerKind, ServerOptions, Service,
};
use kisa_demo::{Demo, MemoryServer, MemoryServers};
use kisa_mail::MailError;
use kisa_mail::ids::AccountId;
use kisa_mail::mutations::ThreadAction;
use kisa_mail::session::{ImapConnector, ImapSession, WatchOptions, WatchOutcome};
use kisa_mail::smtp::{SmtpEnvelope, SmtpSendRequest, SmtpTransport};
use kisa_mail::store::DialectKind;
use tokio_util::sync::CancellationToken;

use crate::support::{Account, NOW, composed, connect_request, password};

const ALL_MAIL: &str = "[Gmail]/All Mail";

pub fn gmail_server(address: &str) -> MemoryServer {
    MemoryServer::new(ServerOptions {
        account_id: AccountId::new(address).expect("an address"),
        capabilities: &["CONDSTORE", "IDLE", "X-GM-EXT-1"],
        files_sent_mail: true,
        folders: &[
            Folder::named("INBOX"),
            Folder::special(ALL_MAIL, "\\All"),
            Folder::special("[Gmail]/Spam", "\\Junk"),
            Folder::special("[Gmail]/Trash", "\\Trash"),
        ],
        kind: ServerKind::Gmail,
    })
}

pub fn folder_server(address: &str) -> MemoryServer {
    MemoryServer::new(ServerOptions {
        account_id: AccountId::new(address).expect("an address"),
        capabilities: &["CONDSTORE", "IDLE"],
        files_sent_mail: false,
        folders: &[
            Folder::named("INBOX"),
            Folder::special("Sent", "\\Sent"),
            Folder::special("Archive", "\\Archive"),
            Folder::special("Trash", "\\Trash"),
        ],
        kind: ServerKind::Folders,
    })
}

pub fn message(id: &str) -> Message {
    Message::parse(&composed(&format!("{id}@kisa.example"), id, &[], id))
}

pub fn at(internal_date: i64) -> Delivery {
    Delivery {
        internal_date,
        ..Delivery::default()
    }
}

fn wait(max: Duration) -> WatchOptions {
    WatchOptions {
        max,
        stop: CancellationToken::new(),
    }
}

/// How a wait in `path` ends when `change` happens during it.
async fn news(server: &MemoryServer, path: &str, change: impl FnOnce()) -> WatchOutcome {
    let mut session = server.session();
    let began = server.next_watch();
    let (outcome, ()) = tokio::join!(session.watch(path, wait(Duration::from_secs(60))), async {
        began.await;
        change();
    });

    outcome.expect("the wait ends")
}

#[tokio::test(start_paused = true)]
async fn a_waiting_client_hears_of_mail_arriving_leaving_and_changing() {
    let server = folder_server("a@kisa.example");
    let uid = server.deliver("INBOX", message("first"), at(1));

    let arrived = news(&server, "INBOX", || {
        server.deliver("INBOX", message("second"), at(2));
    });
    assert_eq!(arrived.await, WatchOutcome::Arrived);

    let read = news(&server, "INBOX", || {
        server.set_flags("INBOX", uid, &["\\Seen"])
    });
    assert_eq!(read.await, WatchOutcome::Changed);

    let archived = news(&server, "INBOX", || {
        server.move_message("INBOX", uid, "Archive");
    });
    assert_eq!(archived.await, WatchOutcome::Changed);

    let elsewhere = news(&server, "INBOX", || {
        server.deliver("Sent", message("third"), at(3));
    });
    assert_eq!(elsewhere.await, WatchOutcome::Quiet);
}

#[tokio::test(start_paused = true)]
async fn a_client_waiting_in_gmails_inbox_hears_of_the_mail_that_all_mail_holds() {
    let server = gmail_server("a@gmail.example");
    let labelled = |labels: &[&str]| Delivery {
        gmail_labels: labels.iter().map(|label| (*label).to_owned()).collect(),
        ..at(1)
    };
    let mut uid = 0;

    let arrived = news(&server, "INBOX", || {
        uid = server.deliver(ALL_MAIL, message("first"), labelled(&["\\Inbox"]));
    });
    assert_eq!(arrived.await, WatchOutcome::Arrived);

    let archived = news(&server, "INBOX", || {
        server.set_gmail_labels(ALL_MAIL, uid, &[]);
    });
    assert_eq!(archived.await, WatchOutcome::Changed);

    let sent = news(&server, "INBOX", || {
        server.deliver(ALL_MAIL, message("second"), labelled(&["\\Sent"]));
    });
    assert_eq!(sent.await, WatchOutcome::Quiet);
}

/// The same Gmail ids, Message-ID, UIDs and UIDVALIDITY in two accounts name different mail.
#[tokio::test]
async fn two_accounts_can_hold_mail_with_the_same_ids() {
    let delivery = |labels: &str| Delivery {
        gmail_labels: vec![labels.to_owned()],
        gmail_message_id: Some("17".to_owned()),
        gmail_thread_id: Some("17".to_owned()),
        ..at(1)
    };
    let mut accounts = Vec::new();

    for address in ["a@gmail.example", "b@gmail.example"] {
        let server = gmail_server(address);
        let text = format!("for {address}");
        let raw = composed("same@kisa.example", "Same", &[], &text);
        server.deliver(ALL_MAIL, Message::parse(&raw), delivery("\\Inbox"));
        accounts.push(Account::on(server, DialectKind::Gmail));
    }

    // Both in one cache, as the app has them.
    let store = Arc::clone(&accounts[0].store);
    accounts[1].store = store;

    for account in &mut accounts {
        account.sync_all().await.expect("the account syncs");
    }

    let [first, second] = &mut accounts[..] else {
        unreachable!("two accounts were made");
    };
    let thread = first.conversation("Same").id;
    assert_eq!(second.conversation("Same").id, thread);

    first.act(&thread, ThreadAction::Trash).await;
    assert!(first.conversation("Same").places().is_in_trash);
    assert!(second.conversation("Same").places().is_in_inbox);
    let text = second.conversation("Same").latest().text.clone();
    assert_eq!(text.as_deref(), Some("for b@gmail.example"));
}

fn send_request(address: &str, to: &[&str]) -> SmtpSendRequest {
    let raw = composed("sent-1@kisa.example", "Hello", &[], "Hello");

    SmtpSendRequest {
        account_id: AccountId::new(address).expect("an address"),
        auth: password(),
        envelope: SmtpEnvelope {
            from: address.to_owned(),
            to: to.iter().map(|one| (*one).to_owned()).collect(),
        },
        message: Arc::from(raw),
        server: Demo::start(NOW).accounts[0].account.smtp.clone(),
    }
}

/// How many copies of sent mail the server keeps after a send that ends as `failure` says.
async fn send(failure: Option<Failure>) -> (Result<Vec<String>, MailError>, u32) {
    let server = gmail_server("a@gmail.example");
    let servers = MemoryServers::new([server.clone()]);

    if let Some(failure) = failure {
        server.fail_next(|command| matches!(command, Command::Send { .. }), failure);
    }

    let sent = servers
        .send(send_request("a@gmail.example", &["to@kisa.example"]))
        .await
        .map(|result| result.refused);
    let state = server.session().status(ALL_MAIL).await;

    (sent, state.expect("the mailbox is there").messages)
}

/// Whether the message went out has to be told apart from whether Kisa can know it did.
#[tokio::test]
async fn a_send_ends_in_each_way_a_real_one_can() {
    assert_eq!(send(None).await, (Ok(Vec::new()), 1));

    let (lost_after, copies) = send(Some(Failure::AnswerLost)).await;
    assert!(matches!(lost_after, Err(MailError::SendUnknown { .. })));
    assert_eq!(copies, 1);

    let (lost_midway, copies) = send(Some(Failure::DroppedAfter(0))).await;
    assert!(matches!(lost_midway, Err(MailError::SendUnknown { .. })));
    assert_eq!(copies, 0);

    let (lost_before, copies) = send(Some(Failure::Dropped)).await;
    assert!(matches!(lost_before, Err(MailError::Connection { .. })));
    assert_eq!(copies, 0);

    let (refused, copies) = send(Some(Failure::Refused)).await;
    assert!(matches!(refused, Err(MailError::SendRejected { .. })));
    assert_eq!(copies, 0);
}

#[tokio::test]
async fn a_send_names_the_recipients_the_server_refused() {
    let server = gmail_server("a@gmail.example");
    let servers = MemoryServers::new([server.clone()]);
    server.refuse_recipients(&["gone@kisa.example"]);

    let some = send_request("a@gmail.example", &["gone@kisa.example", "to@kisa.example"]);
    let sent = servers.send(some).await.expect("one recipient is taken");
    assert_eq!(sent.refused, ["gone@kisa.example"]);

    let none = send_request("a@gmail.example", &["gone@kisa.example"]);
    let refused = servers.send(none).await;
    assert!(matches!(refused, Err(MailError::SendRejected { .. })));
    let state = server.session().status(ALL_MAIL).await;
    assert_eq!(state.expect("the mailbox is there").messages, 1);
}

#[tokio::test]
async fn a_refused_sign_in_opens_no_connection_and_sends_nothing() {
    let demo = Demo::start(NOW);
    let account = &demo.accounts[1].account;
    assert_eq!(account.provider, AccountProvider::Gmail);
    let server = demo.servers.of(&account.account_id).expect("a server");
    server.record_commands();
    server.fail_commands(|command| {
        matches!(command, Command::SignIn { .. }).then_some(Failure::SignInRefused)
    });

    let refused = demo.servers.connect(connect_request(&demo, 1)).await;
    assert!(matches!(refused, Err(MailError::Auth { .. })));

    let request = send_request(account.account_id.as_str(), &["to@kisa.example"]);
    let unsent = demo.servers.send(request).await;
    assert!(matches!(unsent, Err(MailError::Auth { .. })));
    assert_eq!(server.calls(), Vec::<String>::new());

    server.clear_hooks();
    assert!(
        demo.servers
            .connect(connect_request(&demo, 1))
            .await
            .is_ok()
    );
    assert!(matches!(
        server.commands()[..],
        [Command::SignIn {
            service: Service::Imap,
            ..
        }]
    ));
}

#[test]
fn commands_and_messages_print_no_content_and_no_credentials() {
    let command = Command::SignIn {
        auth: password(),
        service: Service::Imap,
    };
    assert_eq!(format!("{command:?}"), "Command(sign in Imap)");

    let request = send_request("a@gmail.example", &["to@kisa.example"]);
    let command = Command::Send {
        envelope: request.envelope,
        message: request.message,
    };
    assert_eq!(format!("{command:?}"), "Command(send)");
    let printed = format!("{:?}", message("private"));
    assert!(!printed.contains("private"), "{printed}");
}
