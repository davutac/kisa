//! What goes to the server, what Sent keeps, and what a failure means.

use std::time::Duration;

use base64::prelude::{BASE64_STANDARD, Engine as _};
use kisa_contracts::{AttentionReason, ReplyAction};
use kisa_demo::server::{Command, Failure, Folder, Service};
use kisa_demo::{
    MemoryServer, server::FOLDER_SERVER_CAPABILITIES, server::ServerKind, server::ServerOptions,
};
use kisa_engine::EngineError;
use kisa_mail::MailError;
use kisa_mail::store::DialectKind;
use kisa_send::mail_send::{NewMail, OutgoingMail, Recipients, ReplyMail, ScheduledSender};
use kisa_send::scheduled::{DeliveryFailure, NotSent, ScheduledDelivery, SentLookup};
use tokio::time::sleep;

use crate::support::mail::{Mail, folders, gmail};
use crate::support::{World, key_of};
use crate::{Mailroom, body, me, new_mail, open_outlook, permit, send};

const SENT: &str = "Sent Messages";

fn is_send(command: &Command) -> bool {
    matches!(command, Command::Send { .. })
}

#[tokio::test(start_paused = true)]
async fn one_copy_is_kept_in_sent_and_only_it_names_the_bcc() {
    let room = Mailroom::open(folders(&me())).await;
    room.world
        .execute("UPDATE mail_accounts SET display_name = 'My Name'");

    let refused = room.send(OutgoingMail::New(new_mail())).await;

    assert_eq!(refused, Ok(Vec::new()));
    let [(to, transmitted)] = &room.sent()[..] else {
        panic!("it is sent once");
    };
    assert_eq!(to[..], ["friend@example.com", "hidden@example.com"]);
    assert!(!transmitted.contains("hidden@example.com"));
    assert!(transmitted.contains("From: \"My Name\" <me@example.com>\r\n"));
    let [(path, copy)] = &room.appended()[..] else {
        panic!("one copy is added");
    };
    assert_eq!(path, SENT);
    assert!(copy.contains("Bcc: hidden@example.com\r\n"));
    assert_eq!(room.cached_copies(SENT), 1);
}

#[tokio::test(start_paused = true)]
async fn providers_that_file_sent_mail_get_no_second_copy() {
    let room = Mailroom::open(gmail(&me())).await;
    assert_eq!(
        room.send(OutgoingMail::New(new_mail())).await,
        Ok(Vec::new())
    );
    assert_eq!(room.sent().len(), 1);
    assert_eq!(room.appended(), []);

    let room = open_outlook().await;
    assert_eq!(
        room.send(OutgoingMail::New(new_mail())).await,
        Ok(Vec::new())
    );
    sleep(Duration::from_secs(20)).await;
    assert_eq!(room.sent().len(), 1);
    assert_eq!(room.appended(), []);
    assert_eq!(room.cached_copies("Sent Items"), 1);
}

#[tokio::test(start_paused = true)]
async fn an_account_without_a_sent_folder_sends_all_the_same() {
    let server = MemoryServer::new(ServerOptions {
        account_id: me(),
        capabilities: FOLDER_SERVER_CAPABILITIES,
        files_sent_mail: false,
        folders: &[Folder::named("INBOX")],
        kind: ServerKind::Folders,
    });
    let room = Mailroom::open((server, DialectKind::Generic)).await;

    assert_eq!(
        room.send(OutgoingMail::New(new_mail())).await,
        Ok(Vec::new())
    );
    assert_eq!(room.sent().len(), 1);
    assert_eq!(room.appended(), []);
}

#[tokio::test(start_paused = true)]
async fn a_copy_that_cannot_be_kept_does_not_fail_the_send() {
    let room = Mailroom::open(folders(&me())).await;
    room.server().fail_commands(|command| {
        matches!(command, Command::Append { .. }).then_some(Failure::Refused)
    });

    assert_eq!(
        room.send(OutgoingMail::New(new_mail())).await,
        Ok(Vec::new())
    );
    assert_eq!(room.sent().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_unknown_outcome_is_said_to_be_one_and_adds_no_copy() {
    let room = Mailroom::open(folders(&me())).await;
    room.server().fail_next(is_send, Failure::AnswerLost);

    let answer = room.send(OutgoingMail::New(new_mail())).await;

    assert!(matches!(
        answer,
        Err(EngineError::Mail(MailError::SendUnknown { .. }))
    ));
    assert_eq!(room.sent().len(), 1);
    assert_eq!(room.appended(), []);
}

#[tokio::test(start_paused = true)]
async fn a_refused_access_token_is_renewed_once_and_the_message_sent_once() {
    let is_smtp_sign_in = |command: &Command| {
        matches!(
            command,
            Command::SignIn {
                service: Service::Smtp,
                ..
            }
        )
    };
    let room = Mailroom::open(folders(&me())).await;
    room.server()
        .fail_next(is_smtp_sign_in, Failure::SignInRefused);

    assert_eq!(
        room.send(OutgoingMail::New(new_mail())).await,
        Ok(Vec::new())
    );
    assert_eq!(room.sent().len(), 1);
    assert_eq!(*room.tokens.refused.lock().expect("no panic"), 1);

    room.server()
        .fail_commands(move |command| is_smtp_sign_in(command).then_some(Failure::SignInRefused));
    let answer = room.send(OutgoingMail::New(new_mail())).await;
    assert!(matches!(
        answer,
        Err(EngineError::Mail(MailError::Auth { .. }))
    ));
    assert_eq!(*room.tokens.given.lock().expect("no panic"), 4);
    assert_eq!(room.sent().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn disconnecting_waits_for_a_message_on_its_way() {
    let room = Mailroom::open(folders(&me())).await;
    let mut held = room.server().hold_commands(is_send);
    let (sender, engine) = (room.sender.clone(), room.world.engine.clone());
    let send = tokio::spawn(async move { send(&sender, OutgoingMail::New(new_mail())).await });
    held.reached_by(1).await;

    let suspend = tokio::spawn(async move { engine.suspend_account(&me()).await });
    sleep(Duration::from_secs(5)).await;
    assert!(!suspend.is_finished());
    held.release();

    assert_eq!(send.await.expect("no panic"), Ok(Vec::new()));
    let _suspended = suspend.await.expect("no panic");
    assert_eq!(
        room.send(OutgoingMail::New(new_mail())).await,
        Err(EngineError::Disconnecting)
    );
    assert_eq!(room.sent().len(), 1);
}

/// The content of every part, which Kisa writes in base64.
fn decoded(message: &str) -> String {
    message
        .split("\r\n\r\n")
        .filter_map(|part| part.split("\r\n--").next())
        .filter_map(|part| BASE64_STANDARD.decode(part.replace("\r\n", "")).ok())
        .map(|bytes| String::from_utf8(bytes).expect("the tests send text"))
        .collect()
}

const FORWARDED: &str = "--b\r\nContent-Type: text/plain\r\n\r\nSee you there\r\n\
    --b\r\nContent-Type: application/pdf; name=\"map.pdf\"\r\n\
    Content-Disposition: attachment; filename=\"map.pdf\"\r\n\r\nTHE MAP\r\n--b--\r\n";

async fn with_a_conversation() -> (Mailroom, ReplyMail) {
    let server = folders(&me());
    Mail {
        body: FORWARDED,
        content_type: "multipart/mixed; boundary=\"b\"",
        headers: &[
            "In-Reply-To: <earlier@example.org>",
            "References: <root@example.org> <earlier@example.org>",
        ],
        ..Mail::new("parent")
    }
    .deliver(&server.0, "INBOX");
    let room = Mailroom::open(server).await;
    let thread = room.world.inbox(&me()).await.remove(0);
    let message_id = room
        .world
        .column::<String>("SELECT message_id FROM mail_messages")
        .remove(0);
    let reply = ReplyMail {
        action: ReplyAction::Reply,
        attachments: Vec::new(),
        body: body(),
        message_id: kisa_contracts::MessageId::new(message_id).expect("a valid id"),
        recipients: Recipients::parse(&["ann@example.org".to_owned()], &[], &[])
            .expect("a valid address"),
        rfc_message_id: None,
        thread: key_of(&thread),
    };

    (room, reply)
}

#[tokio::test(start_paused = true)]
async fn a_reply_is_threaded_under_the_message_it_answers() {
    let (room, reply) = with_a_conversation().await;

    assert_eq!(room.send(OutgoingMail::Reply(reply)).await, Ok(Vec::new()));

    let sent = &room.sent()[0].1;
    assert!(sent.contains("In-Reply-To: <parent@example.org>\r\n"));
    assert!(sent.contains(
        "References: <root@example.org>\r\n <earlier@example.org>\r\n <parent@example.org>\r\n"
    ));
    assert!(sent.contains("Subject: Re: Lunch\r\n"));
    let text = decoded(sent);
    assert!(text.contains("Ann <ann@example.org> wrote:\n> See you there"));
    assert!(!sent.contains("map.pdf"));
    // Filed with the conversation it belongs to.
    assert_eq!(room.world.inbox(&me()).await[0].message_count, 2);
}

#[tokio::test(start_paused = true)]
async fn a_forward_carries_the_original_and_its_files_or_is_not_sent() {
    let (room, reply) = with_a_conversation().await;
    let forward = ReplyMail {
        action: ReplyAction::Forward,
        ..reply
    };

    room.server().fail_next(
        |command| {
            matches!(
                command,
                Command::FetchSection { .. } | Command::Fetch { .. }
            )
        },
        Failure::Dropped,
    );
    assert!(
        room.send(OutgoingMail::Reply(forward.clone()))
            .await
            .is_err()
    );
    assert_eq!(room.sent(), []);

    assert_eq!(
        room.send(OutgoingMail::Reply(forward)).await,
        Ok(Vec::new())
    );
    let sent = &room.sent()[0].1;
    assert!(sent.contains("Subject: Fwd: Lunch\r\n"));
    assert!(sent.contains("filename=\"map.pdf\""));
    let text = decoded(sent);
    assert!(text.contains("See you there"));
    assert!(text.contains("THE MAP"));
}

#[tokio::test(start_paused = true)]
async fn a_scheduled_message_is_found_in_sent_mail_by_its_id() {
    for server in [folders(&me()), gmail(&me())] {
        let room = Mailroom::open(server).await;
        let scheduled = ScheduledSender::new(room.sender.clone(), || true);
        let mail = kisa_send::mail_send::NewMail {
            message_id: Some("<abc@scheduled.kisa.invalid>".to_owned()),
            ..new_mail()
        };
        let find = async |id| scheduled.find_sent(&me(), id).await;
        assert_eq!(
            find("<abc@scheduled.kisa.invalid>").await,
            SentLookup::Missing
        );

        assert_eq!(
            send_as_due(&scheduled, OutgoingMail::New(mail)).await,
            Ok(Vec::new())
        );
        // This Gmail files nothing itself, so its copy is put there.
        for (_, sent) in room.sent().iter().filter(|_| room.appended().is_empty()) {
            room.server().deliver(
                crate::support::mail::ALL_MAIL,
                kisa_demo::server::Message::parse(sent.as_bytes()),
                kisa_demo::server::Delivery::default(),
            );
        }

        assert_eq!(
            find("<abc@scheduled.kisa.invalid>").await,
            SentLookup::Found
        );
        assert_eq!(
            find("<other@scheduled.kisa.invalid>").await,
            SentLookup::Missing
        );
        room.server().fail_commands(|_| Some(Failure::Dropped));
        assert_eq!(
            find("<abc@scheduled.kisa.invalid>").await,
            SentLookup::Later { retry_after: None }
        );
    }
}

#[tokio::test(start_paused = true)]
async fn only_a_failure_that_certainly_sent_nothing_may_be_tried_again() {
    let wait = Some(Duration::from_secs(90));
    let later = |retry_after| DeliveryFailure::Deferred { retry_after };
    let refused = DeliveryFailure::Refused;
    let room = Mailroom::open(folders(&me())).await;
    let scheduled = ScheduledSender::new(room.sender.clone(), || true);

    for (failure, means) in [
        (Failure::Dropped, later(None)),
        (Failure::Throttled { retry_after: wait }, later(wait)),
        (Failure::Refused, refused(AttentionReason::DeliveryRejected)),
        (
            Failure::SignInRefused,
            refused(AttentionReason::AccountActionRequired),
        ),
        (Failure::DroppedAfter(0), DeliveryFailure::Unknown),
        (Failure::AnswerLost, DeliveryFailure::Unknown),
    ] {
        room.server()
            .fail_commands(move |command| is_send(command).then_some(failure));

        assert_eq!(
            failure_of(&scheduled, new_mail()).await,
            means,
            "{failure:?}"
        );
    }

    let gone = Mailroom::new(World::new([folders(&crate::support::account(
        "other@example.com",
    ))]));
    let scheduled = ScheduledSender::new(gone.sender, || true);
    assert_eq!(
        failure_of(&scheduled, new_mail()).await,
        refused(AttentionReason::AccountActionRequired)
    );
}

async fn send_as_due(
    scheduled: &ScheduledSender,
    mail: OutgoingMail,
) -> Result<Vec<String>, NotSent> {
    scheduled.write(mail).await?(permit()).await
}

async fn failure_of(scheduled: &ScheduledSender, mail: NewMail) -> DeliveryFailure {
    let sent = send_as_due(scheduled, OutgoingMail::New(mail)).await;

    sent.expect_err("it is not sent").failure
}

/// A reply reads the conversation and a forward its files first. What goes wrong there leaves nothing
/// to look for in sent mail.
#[tokio::test(start_paused = true)]
async fn a_forward_that_could_not_be_written_out_is_tried_again_under_its_own_id() {
    let (room, reply) = with_a_conversation().await;
    let scheduled = ScheduledSender::new(room.sender.clone(), || true);
    let forward = OutgoingMail::Reply(ReplyMail {
        action: ReplyAction::Forward,
        rfc_message_id: Some("<abc@example.com>".to_owned()),
        ..reply.clone()
    });

    for failure in [Failure::Dropped, Failure::AnswerLost] {
        room.server().fail_next(
            |command| {
                matches!(
                    command,
                    Command::FetchSection { .. } | Command::Fetch { .. }
                )
            },
            failure,
        );
        let answer = send_as_due(&scheduled, forward.clone()).await;

        assert_eq!(
            answer.expect_err("it is not sent").failure,
            DeliveryFailure::Deferred { retry_after: None },
            "{failure:?}"
        );
    }

    assert_eq!(send_as_due(&scheduled, forward).await, Ok(Vec::new()));
    let sent = room.sent();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].1.contains("Message-ID: <abc@example.com>\r\n"));
}

/// Another message of the conversation has other files, which the user did not mean to pass on.
#[tokio::test(start_paused = true)]
async fn nothing_is_sent_about_another_message_than_the_one_that_is_gone() {
    let (room, reply) = with_a_conversation().await;
    let scheduled = ScheduledSender::new(room.sender.clone(), || true);

    for action in [ReplyAction::Reply, ReplyAction::Forward] {
        let gone = OutgoingMail::Reply(ReplyMail {
            action,
            message_id: kisa_contracts::MessageId::new("gone").expect("a valid id"),
            ..reply.clone()
        });

        let answer = send_as_due(&scheduled, gone).await;

        assert_eq!(
            answer.expect_err("there is nothing to answer").failure,
            DeliveryFailure::Refused(AttentionReason::MessageInvalid)
        );
    }

    assert_eq!(room.sent(), []);
}
