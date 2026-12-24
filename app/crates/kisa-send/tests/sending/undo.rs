//! Messages that wait for Undo: out of reach while they do, and never lost.

use std::time::Duration;

use kisa_contracts::{
    AccountId, CancelOutcome, DraftChange, DraftDiscard, DraftId, DraftInput, DraftKind, KisaEvent,
    NewMessage, SendResult, UndoSendSeconds, UserError,
};
use kisa_demo::server::{Command, Failure};
use tokio::time::sleep;

use crate::support::mail::folders;
use crate::{Mailroom, OTHER_WINDOW, WINDOW, body, me};

const HALFWAY: Duration = Duration::from_secs(5);

fn draft_id() -> DraftId {
    DraftId::new("draft").expect("a draft id")
}

fn draft() -> DraftInput {
    DraftInput {
        account_id: Some(me()),
        attachments: Vec::new(),
        bcc: Vec::new(),
        body: body(),
        cc: Vec::new(),
        id: draft_id(),
        kind: DraftKind::New,
        message_id: None,
        signature: None,
        signature_removed: false,
        subject: "Plans".to_owned(),
        thread_id: None,
        to: vec!["friend@example.com".to_owned()],
    }
}

fn message() -> NewMessage {
    NewMessage {
        account_id: me(),
        attachments: Vec::new(),
        bcc: Vec::new(),
        body: body(),
        cc: Vec::new(),
        draft_id: Some(draft_id()),
        signature: None,
        subject: "Plans".to_owned(),
        to: vec!["friend@example.com".to_owned()],
    }
}

fn sent() -> Result<SendResult, UserError> {
    Ok(SendResult::Sent {
        refused_recipients: Vec::new(),
    })
}

async fn with_a_draft() -> Mailroom {
    let room = Mailroom::open(folders(&me())).await;
    room.drafts
        .save(WINDOW, draft())
        .await
        .expect("it is saved");

    room
}

async fn stashed(room: &Mailroom) -> usize {
    let accounts: [AccountId; 1] = [me()];

    room.drafts
        .list_stashed(WINDOW, &accounts)
        .await
        .expect("drafts are listed")
        .len()
}

/// Whether each window was shown the draft or its end, by the last it heard since `since`.
fn last_shown(room: &Mailroom, since: usize) -> [Option<bool>; 2] {
    let events = room.world.app.events.all();

    [WINDOW, OTHER_WINDOW].map(|window| {
        events
            .iter()
            .skip(since)
            .rev()
            .find_map(|event| match event {
                KisaEvent::DraftChanged { to, change } if *to == window => {
                    Some(matches!(change, DraftChange::Upsert(_)))
                }
                _ => None,
            })
    })
}

#[tokio::test(start_paused = true)]
async fn a_message_waiting_for_undo_is_out_of_reach_and_its_draft_goes_once_sent() {
    let room = with_a_draft().await;
    let since = room.world.app.events.count();
    let discard = DraftDiscard {
        account_id: Some(me()),
        draft_id: draft_id(),
        preserve_attachments: false,
    };
    let meanwhile = async {
        sleep(HALFWAY).await;

        (
            stashed(&room).await,
            room.sent().len(),
            room.drafts.save(OTHER_WINDOW, draft()).await.is_err(),
            room.drafts.discard(&discard).await.is_err(),
        )
    };

    let (answer, seen) = tokio::join!(
        room.outbox.send(WINDOW, message(), UndoSendSeconds::S10),
        meanwhile
    );

    assert_eq!(seen, (0, 0, true, true));
    assert_eq!(answer, sent());
    assert_eq!(room.sent().len(), 1);
    assert_eq!(stashed(&room).await, 0);
    assert_eq!(last_shown(&room, since), [Some(false); 2]);
}

#[tokio::test(start_paused = true)]
async fn undo_sends_nothing_and_gives_the_draft_back_to_every_window() {
    let room = with_a_draft().await;
    let since = room.world.app.events.count();
    let undo = async {
        sleep(HALFWAY).await;

        room.drafts.cancel_send(WINDOW, &me(), &draft_id()).await
    };

    let (answer, undone) = tokio::join!(
        room.outbox.send(WINDOW, message(), UndoSendSeconds::S10),
        undo
    );

    assert_eq!(answer, Ok(SendResult::Canceled));
    assert_eq!(undone, Ok(CancelOutcome::Canceled));
    assert_eq!(last_shown(&room, since), [Some(true); 2]);
    assert_eq!(stashed(&room).await, 1);
    sleep(HALFWAY * 10).await;
    assert_eq!(room.sent(), []);
}

#[tokio::test(start_paused = true)]
async fn a_message_that_was_not_sent_is_a_draft_again() {
    let room = with_a_draft().await;
    let since = room.world.app.events.count();
    room.server().fail_commands(|command| {
        matches!(command, Command::Send { .. }).then_some(Failure::Refused)
    });

    let answer = room
        .outbox
        .send(WINDOW, message(), UndoSendSeconds::S0)
        .await;

    assert_eq!(
        answer,
        Err(UserError::from("The mail server refused this message"))
    );
    assert_eq!(stashed(&room).await, 1);
    assert_eq!(last_shown(&room, since), [Some(true); 2]);
}

#[tokio::test(start_paused = true)]
async fn quitting_sends_what_still_waits() {
    let room = with_a_draft().await;
    let quit = async {
        sleep(HALFWAY).await;
        room.drafts.release_held().await;

        room.sent().len()
    };

    let (answer, sent_by_then) = tokio::join!(
        room.outbox.send(WINDOW, message(), UndoSendSeconds::S30),
        quit
    );

    assert_eq!(sent_by_then, 1);
    assert_eq!(answer, sent());
}
