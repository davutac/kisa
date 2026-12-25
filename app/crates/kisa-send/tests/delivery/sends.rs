//! Messages the user sends now: with Undo, and through a quit, a crash and a lost connection.

use std::time::Duration;

use kisa_contracts::{
    AttentionReason, CancelOutcome, DraftChange, DraftDiscard, DraftInput, DraftKind, KisaEvent,
    MessageId, OutcomeKind, Reply, ScheduledKey, ScheduledPageRequest, ScheduledSummary,
    SendResult, ThreadId, ThreadKey, UndoSendSeconds, UserError,
};
use kisa_db::Mode;
use kisa_send::scheduled::{DeliveryFailure, OutcomePresenter, SentLookup};
use tokio::time::{sleep, timeout};
use tokio_util::sync::CancellationToken;

use crate::support::{App, MINUTE, OTHER_WINDOW, REFUSAL, WINDOW, account, draft, key};

const SECOND: Duration = Duration::from_secs(1);

fn seconds(seconds: u32) -> Duration {
    SECOND * seconds
}

fn sent() -> Reply<SendResult> {
    Ok(SendResult::Sent {
        refused_recipients: Vec::new(),
    })
}

fn reply(id: &str) -> DraftInput {
    DraftInput {
        kind: DraftKind::Reply,
        message_id: Some(MessageId::new("message").expect("an id")),
        subject: String::new(),
        thread_id: Some(thread().thread_id),
        ..draft(&key(id))
    }
}

fn thread() -> ThreadKey {
    ThreadKey {
        account_id: account("one@example.com"),
        thread_id: ThreadId::new("thread").expect("an id"),
    }
}

impl App {
    fn send(
        &self,
        draft: DraftInput,
        undo: UndoSendSeconds,
    ) -> impl Future<Output = Reply<SendResult>> + use<> {
        self.scheduled.send(WINDOW, draft, undo)
    }

    fn undo(&self, id: &str) -> impl Future<Output = Reply<CancelOutcome>> + use<> {
        self.scheduled.cancel_send(WINDOW, &key(id))
    }

    /// Ends the app in the middle, as a crash does: nothing that runs goes on.
    async fn crash_after(&mut self, running: Duration, draft: DraftInput, undo: UndoSendSeconds) {
        let everything = async {
            let _ = tokio::join!(self.run_for(seconds(3600)), self.send(draft, undo));
        };
        assert!(timeout(running, everything).await.is_err());
        self.restart();
    }

    async fn stashed(&self) -> usize {
        self.drafts
            .list_stashed(WINDOW, &[account("one@example.com")])
            .await
            .expect("drafts are listed")
            .len()
    }

    async fn draft_of_the_thread(&self) -> Option<String> {
        let draft = self.drafts.load_for_thread(WINDOW, &thread()).await;

        draft
            .expect("it is read")
            .map(|draft| draft.input.id.as_str().to_owned())
    }

    async fn listed(&self) -> Vec<ScheduledSummary> {
        let request = ScheduledPageRequest {
            account_ids: vec![account("one@example.com")],
            cursor: None,
        };

        self.scheduled
            .list_page(&request)
            .await
            .expect("they are listed")
            .items
    }

    /// Whether each window was shown the draft or its end, by the last it heard.
    fn last_shown(&self) -> [Option<bool>; 2] {
        let events = self.events.lock().expect("no panic");

        [WINDOW, OTHER_WINDOW].map(|window| {
            events.iter().rev().find_map(|event| match event {
                KisaEvent::DraftChanged { to, change } if *to == window => {
                    Some(matches!(change, DraftChange::Upsert(_)))
                }
                _ => None,
            })
        })
    }
}

#[tokio::test(start_paused = true)]
async fn a_message_waiting_for_undo_is_out_of_reach_and_its_draft_goes_once_sent() {
    let app = App::start().await;
    app.server.refuse_recipients(&["gone@example.com"]);
    let discard = DraftDiscard {
        account_id: Some(account("one@example.com")),
        draft_id: key("draft").draft_id,
        preserve_attachments: false,
    };
    let meanwhile = async {
        sleep(seconds(5)).await;

        (
            app.stashed().await,
            app.listed().await.len(),
            app.server.sent().len(),
            app.drafts
                .save(OTHER_WINDOW, draft(&key("draft")))
                .await
                .is_err(),
            app.drafts.discard(&discard).await.is_err(),
            app.send(draft(&key("draft")), UndoSendSeconds::S0).await,
        )
    };

    let ((), answer, seen) = tokio::join!(
        app.run_for(seconds(20)),
        app.send(draft(&key("draft")), UndoSendSeconds::S10),
        meanwhile
    );

    let twice = Err(UserError::from("This message is already being sent"));
    assert_eq!(seen, (0, 0, 0, true, true, twice));
    assert_eq!(
        answer,
        Ok(SendResult::Sent {
            refused_recipients: vec!["gone@example.com".to_owned()]
        })
    );
    assert_eq!(app.server.sent().len(), 1);
    assert_eq!((app.stashed().await, app.status().await), (0, None));
    assert_eq!(app.last_shown(), [Some(false); 2]);
    // The window that sent it was told, and nobody else.
    assert_eq!(app.server.outcomes(), []);
}

#[tokio::test(start_paused = true)]
async fn undo_sends_nothing_and_gives_the_draft_back_to_every_window() {
    let app = App::start().await;
    let undo = async {
        sleep(seconds(5)).await;
        let elsewhere = app.scheduled.cancel_send(OTHER_WINDOW, &key("draft")).await;
        assert!(elsewhere.is_err());

        app.undo("draft").await
    };

    let ((), answer, undone) = tokio::join!(
        app.run_for(seconds(60)),
        app.send(draft(&key("draft")), UndoSendSeconds::S10),
        undo
    );

    assert_eq!(answer, Ok(SendResult::Canceled));
    assert_eq!(undone, Ok(CancelOutcome::Canceled));
    assert_eq!(app.last_shown(), [Some(true); 2]);
    assert_eq!((app.stashed().await, app.status().await), (1, None));
    assert_eq!(app.server.sent().len(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_message_the_server_refuses_is_a_draft_again() {
    let app = App::start().await;
    app.server.answer(Err(DeliveryFailure::Refused(
        AttentionReason::DeliveryRejected,
    )));

    let ((), answer) = tokio::join!(
        app.run_for(seconds(5)),
        app.send(draft(&key("draft")), UndoSendSeconds::S0)
    );

    assert_eq!(answer, Err(UserError::from(REFUSAL)));
    assert_eq!((app.stashed().await, app.status().await), (1, None));
    assert_eq!(app.last_shown(), [Some(true); 2]);
    assert_eq!(app.server.outcomes(), []);
}

#[tokio::test(start_paused = true)]
async fn a_message_goes_out_once_after_a_crash_whenever_that_was() {
    // While it waited for Undo.
    let mut app = App::start().await;
    app.crash_after(seconds(5), draft(&key("draft")), UndoSendSeconds::S30)
        .await;
    assert_eq!(app.server.sent().len(), 0);

    app.run_for(seconds(60)).await;

    assert_eq!(app.server.sent().len(), 1);
    assert_eq!(app.server.outcomes(), [OutcomeKind::Sent]);
    assert_eq!((app.stashed().await, app.status().await), (0, None));

    // While the server had it: it is looked for, and not sent again.
    let mut app = App::start().await;
    app.server.take(seconds(60));
    app.server.find(SentLookup::Found);
    app.crash_after(seconds(5), draft(&key("draft")), UndoSendSeconds::S0)
        .await;

    app.run_for(seconds(120)).await;

    assert_eq!(app.server.sent().len(), 1);
    assert_eq!(
        app.server.sent()[0].message_id.as_ref(),
        Some(&app.server.looked_for()[0].1)
    );
    assert_eq!(app.server.outcomes(), [OutcomeKind::Sent]);
    assert_eq!((app.stashed().await, app.status().await), (0, None));
}

#[tokio::test(start_paused = true)]
async fn quitting_sends_what_waits_for_undo_and_what_is_sent_meanwhile() {
    let app = App::start().await;
    let quit = async {
        sleep(seconds(5)).await;
        app.scheduled.finish_sends().await;
        assert_eq!(app.server.sent().len(), 1);

        app.send(draft(&key("last")), UndoSendSeconds::S30).await
    };

    let ((), first, last) = tokio::join!(
        app.run_for(seconds(10)),
        app.send(draft(&key("draft")), UndoSendSeconds::S30),
        quit
    );

    assert_eq!((first, last), (sent(), sent()));
    assert_eq!(app.server.sent().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_message_that_cannot_go_out_now_waits_with_scheduled_mail_and_goes_out_later() {
    for (offline, failure) in [
        (true, None),
        (false, Some(DeliveryFailure::Deferred { retry_after: None })),
    ] {
        let mut app = App::start().await;
        app.server.set_offline(offline);
        if let Some(failure) = failure {
            app.server.answer(Err(failure));
        }

        let ((), answer) = tokio::join!(
            app.run_for(seconds(20)),
            app.send(reply("draft"), UndoSendSeconds::S5)
        );

        assert_eq!(answer, Ok(SendResult::Waiting));
        let [listed] = &app.listed().await[..] else {
            panic!("it is listed");
        };
        assert!(listed.is_reply);
        assert_eq!(app.last_shown(), [Some(false); 2]);
        assert_eq!(app.undo("draft").await, Ok(CancelOutcome::TooLate));

        app.server.set_offline(false);
        app.restart();
        app.run_for(seconds(120)).await;

        let sent = app.server.sent_replies();
        assert_eq!(sent.last().map(|mail| &mail.thread), Some(&thread()));
        assert_eq!(app.server.outcomes(), [OutcomeKind::Sent]);
        assert_eq!(app.status().await, None);
    }
}

#[tokio::test(start_paused = true)]
async fn an_unknown_outcome_is_not_waited_for_and_never_sent_again() {
    let app = App::start().await;
    app.server.answer(Err(DeliveryFailure::Unknown));

    let ((), answer) = tokio::join!(
        app.run_for(seconds(300)),
        app.send(draft(&key("draft")), UndoSendSeconds::S0)
    );

    assert_eq!(answer, Ok(SendResult::Unconfirmed));
    assert_eq!(app.server.sent().len(), 1);
    assert_eq!(
        app.listed().await[0].attention_reason,
        Some(AttentionReason::OutcomeUnknown)
    );
    assert_eq!(app.server.outcomes(), [OutcomeKind::Attention]);
}

#[tokio::test(start_paused = true)]
async fn a_second_reply_to_a_conversation_does_not_touch_the_one_being_sent() {
    let app = App::start().await;
    let meanwhile = async {
        sleep(seconds(5)).await;
        assert_eq!(app.draft_of_the_thread().await, None);
        app.drafts
            .save(WINDOW, reply("second"))
            .await
            .expect("it is saved");

        // Going back to the first would lose one of them.
        app.undo("first").await
    };

    let ((), answer, undone) = tokio::join!(
        app.run_for(seconds(20)),
        app.send(reply("first"), UndoSendSeconds::S10),
        meanwhile
    );

    assert_eq!(undone, Ok(CancelOutcome::TooLate));
    assert_eq!(answer, sent());
    assert_eq!(app.server.sent_replies().len(), 1);
    assert_eq!(app.draft_of_the_thread().await.as_deref(), Some("second"));
}

#[tokio::test(start_paused = true)]
async fn a_refused_reply_goes_back_to_its_conversation_or_waits_until_there_is_room() {
    let app = App::start().await;
    app.server
        .always_fail(DeliveryFailure::Refused(AttentionReason::DeliveryRejected));

    let ((), answer) = tokio::join!(
        app.run_for(seconds(5)),
        app.send(reply("first"), UndoSendSeconds::S0)
    );
    assert_eq!(answer, Err(UserError::from(REFUSAL)));
    assert_eq!(app.draft_of_the_thread().await.as_deref(), Some("first"));

    let second = async {
        sleep(seconds(5)).await;
        app.drafts
            .save(WINDOW, reply("second"))
            .await
            .expect("it is saved")
    };
    let ((), answer, _) = tokio::join!(
        app.run_for(seconds(20)),
        app.send(reply("first"), UndoSendSeconds::S10),
        second
    );
    assert_eq!(answer, Ok(SendResult::NeedsAttention));
    assert_eq!(app.server.outcomes(), [OutcomeKind::Attention]);
    assert_eq!(app.listed().await.len(), 1);
    assert!(
        app.scheduled
            .begin_edit(WINDOW, &key("first"))
            .await
            .is_err()
    );
    assert!(app.scheduled.cancel_to_stash(&key("first")).await.is_err());

    let discard = DraftDiscard {
        account_id: Some(account("one@example.com")),
        draft_id: key("second").draft_id,
        preserve_attachments: false,
    };
    app.drafts.discard(&discard).await.expect("it is discarded");
    app.scheduled
        .cancel_to_stash(&key("first"))
        .await
        .expect("there is room again");
    assert_eq!(app.draft_of_the_thread().await.as_deref(), Some("first"));
}

#[tokio::test(start_paused = true)]
async fn a_server_that_takes_its_time_holds_up_no_other_message() {
    let app = App::start().await;
    app.server.take(seconds(90));
    let others = async {
        sleep(SECOND).await;
        app.schedule("scheduled", MINUTE).await;
        app.send(draft(&key("second")), UndoSendSeconds::S0).await
    };

    let ((), first, second) = tokio::join!(
        app.run_for(seconds(200)),
        app.send(draft(&key("first")), UndoSendSeconds::S0),
        others
    );

    assert_eq!((first, second), (sent(), sent()));
    assert_eq!(app.server.sent_at(), [0, 0, 1]);
    // Those under way are not taken for unanswered ones.
    assert_eq!(app.server.looked_for(), []);
}

#[tokio::test(start_paused = true)]
async fn what_was_attached_is_sent_though_the_file_is_gone_by_then() {
    let app = App::start().await;
    let (path, attachment) = app.attach("notes.txt", "as sent");
    let input = DraftInput {
        attachments: vec![attachment],
        ..draft(&key("draft"))
    };
    let delete = async {
        sleep(seconds(5)).await;
        std::fs::remove_file(path).expect("the file is deleted");
    };

    let ((), answer, ()) = tokio::join!(
        app.run_for(seconds(20)),
        app.send(input, UndoSendSeconds::S10),
        delete
    );

    assert_eq!(answer, sent());
    assert_eq!(&*app.server.sent()[0].attachments[0].bytes, b"as sent");
}

#[tokio::test(start_paused = true)]
async fn disconnecting_the_account_ends_what_was_on_its_way() {
    let app = App::start().await;
    let disconnect = async {
        sleep(seconds(5)).await;
        app.scheduled
            .forget_account(&account("one@example.com"))
            .await
            .expect("it is forgotten");
    };

    let ((), answer, ()) = tokio::join!(
        app.run_for(seconds(60)),
        app.send(draft(&key("draft")), UndoSendSeconds::S10),
        disconnect
    );

    assert!(answer.is_err());
    assert_eq!(app.server.sent().len(), 0);
    assert_eq!(app.status().await, None);
}

/// Sent in the moment between the window opening and the worker starting.
#[tokio::test(start_paused = true)]
async fn a_message_sent_before_the_worker_runs_is_answered_all_the_same() {
    let app = App::start().await;
    app.server.set_offline(true);
    let mut send = std::pin::pin!(app.send(draft(&key("draft")), UndoSendSeconds::S5));
    assert!(futures::poll!(&mut send).is_pending());
    assert!(app.status().await.is_some());

    app.run_for(seconds(30)).await;

    assert_eq!(
        futures::poll!(&mut send),
        std::task::Poll::Ready(Ok(SendResult::Waiting))
    );
}

#[tokio::test(start_paused = true)]
async fn undo_finds_a_message_whose_files_are_still_being_copied() {
    let app = App::start().await;
    let (_, attachment) = app.attach("notes.txt", "as sent");
    let input = DraftInput {
        attachments: vec![attachment],
        ..draft(&key("draft"))
    };
    let send = app.send(input, UndoSendSeconds::S10);

    // Asked for before the message is stored.
    let ((), undone, answer) =
        tokio::join!(biased; app.run_for(seconds(30)), app.undo("draft"), send);

    assert_eq!(undone, Ok(CancelOutcome::Canceled));
    assert_eq!(answer, Ok(SendResult::Canceled));
    assert_eq!(app.server.sent().len(), 0);
    assert_eq!(app.stashed().await, 1);
}

/// Before what it returns is even looked at, as when the window closes in that moment.
#[tokio::test(start_paused = true)]
async fn quitting_waits_for_a_message_from_the_moment_it_is_sent() {
    let app = App::start().await;
    let send = app
        .scheduled
        .send(WINDOW, draft(&key("draft")), UndoSendSeconds::S30);
    let quit = async {
        app.scheduled.finish_sends().await;

        app.server.sent().len()
    };

    let ((), sent_by_then, answer) = tokio::join!(biased; app.run_for(seconds(5)), quit, send);

    assert_eq!((sent_by_then, answer), (1, sent()));
}

#[tokio::test(start_paused = true)]
async fn a_message_that_cannot_be_written_out_yet_is_never_taken_for_sent() {
    let mut app = App::start().await;
    app.server.write_for(seconds(60));
    app.crash_after(seconds(30), draft(&key("draft")), UndoSendSeconds::S0)
        .await;
    assert_eq!(app.server.written(), 1);
    app.server.write_for(Duration::ZERO);
    app.server
        .fail_to_write(DeliveryFailure::Deferred { retry_after: None });

    app.run_for(seconds(30)).await;
    assert_eq!(app.server.sent().len(), 0);
    app.run_for(seconds(120)).await;

    assert_eq!(app.server.sent().len(), 1);
    assert_eq!(app.server.looked_for(), []);
    assert_eq!(app.server.outcomes(), [OutcomeKind::Sent]);
}

/// The disk was full in that moment, say.
#[tokio::test(start_paused = true)]
async fn a_message_whose_attempt_could_not_be_stored_goes_out_without_a_restart() {
    let app = App::start().await;
    app.execute(
        "CREATE TRIGGER broken BEFORE UPDATE OF status ON scheduled_messages
         WHEN NEW.status = 'sending' BEGIN SELECT RAISE(FAIL, 'broken'); END",
    )
    .await;
    let send = async {
        let answer = app.send(draft(&key("draft")), UndoSendSeconds::S0).await;
        assert_eq!(app.server.sent().len(), 0);
        app.execute("DROP TRIGGER broken").await;

        answer
    };

    let ((), answer) = tokio::join!(app.run_for(seconds(120)), send);

    assert_eq!(answer, Ok(SendResult::Waiting));
    assert_eq!(app.server.sent().len(), 1);
    assert_eq!(app.server.outcomes(), [OutcomeKind::Sent]);
}

#[tokio::test(start_paused = true)]
async fn a_message_that_cannot_be_read_holds_up_no_other() {
    let app = App::start().await;
    app.schedule("bad", 10_000).await;
    app.schedule("next", 20_000).await;
    app.execute("UPDATE mail_drafts SET kind = 'unknown' WHERE id = 'bad'")
        .await;

    app.run_for(seconds(60)).await;

    assert_eq!(app.server.sent().len(), 1);
    assert_eq!(
        app.server.outcomes(),
        [OutcomeKind::Attention, OutcomeKind::Sent]
    );
    assert_eq!(
        app.status().await,
        Some(("attention".to_owned(), Some("message-invalid".to_owned())))
    );
}

#[tokio::test(start_paused = true)]
async fn a_draft_saved_without_an_account_is_sent_from_the_one_chosen() {
    let app = App::start().await;
    let input = draft(&key("draft"));
    let unowned = DraftInput {
        account_id: None,
        ..input.clone()
    };
    app.drafts.save(WINDOW, unowned).await.expect("it is saved");

    let ((), answer) = tokio::join!(
        app.run_for(seconds(5)),
        app.send(input, UndoSendSeconds::S0)
    );

    assert_eq!(answer, sent());
}

/// With the threads of the real database: the user is told while an attempt under way tells too.
#[tokio::test]
async fn being_woken_while_the_user_is_told_does_not_stop_the_worker() {
    struct Waking<'a>(&'a App);

    impl OutcomePresenter for Waking<'_> {
        fn present(&self, _: &ScheduledKey, _: OutcomeKind) -> bool {
            self.0.scheduled.wake();

            true
        }
    }

    let app = App::with_database(Mode::Threads).await;
    app.schedule("first", 10).await;
    app.schedule("second", 250).await;
    let stop = CancellationToken::new();
    let presenter = Waking(&app);
    let both_sent = async {
        while app.status().await.is_some() {
            sleep(Duration::from_millis(5)).await;
        }

        stop.cancel();
    };

    let ended = timeout(seconds(20), async {
        tokio::join!(
            app.scheduled.run(&*app.server, &presenter, &stop),
            both_sent
        )
    });

    ended.await.expect("the worker goes on");
    assert_eq!(app.server.sent().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn quitting_right_after_undo_does_not_send_the_message() {
    let app = App::start().await;
    let (_, attachment) = app.attach("notes.txt", "hello");
    let input = DraftInput {
        attachments: vec![attachment],
        ..draft(&key("draft"))
    };

    // Its files are still being copied when both are asked for.
    let sending = app.send(input, UndoSendSeconds::S10);
    let undoing = app.undo("draft");
    let quitting = app.scheduled.finish_sends();
    let ((), (), undone, answer) = tokio::join!(
        biased;
        app.run_for(seconds(30)),
        quitting,
        undoing,
        sending
    );

    assert_eq!(undone, Ok(CancelOutcome::Canceled));
    assert_eq!(answer, Ok(SendResult::Canceled));
    assert!(app.server.sent().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_message_goes_out_whose_window_closes_before_its_files_are_copied() {
    let app = App::start().await;
    let (_, attachment) = app.attach("notes.txt", "hello");
    let input = DraftInput {
        attachments: vec![attachment],
        ..draft(&key("draft"))
    };

    let sending = app.send(input.clone(), UndoSendSeconds::S10);
    app.attachments.window_closed(WINDOW);
    let ((), answer) = tokio::join!(app.run_for(seconds(25)), sending);

    assert_eq!(answer, sent());
    // After that, the window's files are nobody's to attach.
    assert!(app.attachments.records(WINDOW, &input.attachments).is_err());
}

#[tokio::test(start_paused = true)]
async fn a_message_that_cannot_be_read_can_be_discarded() {
    let app = App::start().await;
    app.schedule("bad", 10_000).await;
    app.execute("UPDATE mail_drafts SET kind = 'unknown' WHERE id = 'bad'")
        .await;
    app.run_for(seconds(60)).await;
    assert_eq!(app.listed().await.len(), 1);

    app.scheduled
        .discard(&key("bad"))
        .await
        .expect("it is deleted");

    assert!(app.listed().await.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_message_with_unreadable_recipients_is_listed_and_can_be_discarded() {
    let app = App::start().await;
    app.schedule("bad", 10_000).await;
    app.schedule("next", 20_000).await;
    app.execute("UPDATE mail_drafts SET cc = 'broken' WHERE id = 'bad'")
        .await;
    app.run_for(seconds(60)).await;
    assert_eq!(app.server.sent().len(), 1);
    assert_eq!(app.listed().await.len(), 1);
    assert!(app.scheduled.discard(&key("bad")).await.is_ok());
}

#[tokio::test(start_paused = true)]
async fn an_unreadable_outcome_holds_up_no_other_message() {
    let app = App::start().await;
    app.schedule("bad", 10_000).await;
    app.schedule("next", 20_000).await;
    app.execute("UPDATE scheduled_messages SET revision = 4294967296 WHERE draft_id = 'bad'")
        .await;
    app.run_for(seconds(180)).await;
    assert_eq!(app.server.sent().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_unreadable_message_id_holds_up_no_other_message() {
    let app = App::start().await;
    app.schedule("bad", 10_000).await;
    app.schedule("next", 20_000).await;
    app.execute(
        "UPDATE scheduled_messages
         SET status = 'sending', attempt_id = 'a', next_attempt_at = NULL, rfc_message_id = x'ff'
         WHERE draft_id = 'bad'",
    )
    .await;
    app.run_for(seconds(180)).await;
    assert_eq!(app.server.sent().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_message_with_an_unreadable_signature_can_be_discarded() {
    let app = App::start().await;
    app.schedule("bad", 10_000).await;
    app.execute("UPDATE mail_drafts SET signature_snapshot='broken' WHERE id='bad'")
        .await;
    app.run_for(seconds(60)).await;
    assert_eq!(app.listed().await.len(), 1);
    app.scheduled
        .discard(&key("bad"))
        .await
        .expect("it is done");
}

#[tokio::test(start_paused = true)]
async fn a_message_on_its_way_cannot_be_discarded_as_scheduled_mail() {
    let app = App::start().await;
    let mut send = std::pin::pin!(app.send(draft(&key("draft")), UndoSendSeconds::S10));
    assert!(futures::poll!(&mut send).is_pending());
    assert!(app.status().await.is_some());
    assert!(app.listed().await.is_empty());
    let result = app.scheduled.discard(&key("draft")).await;
    app.run_for(seconds(60)).await;
    assert!(result.is_err());
    assert!(
        futures::poll!(&mut send).is_ready(),
        "the window that sent it hears of it"
    );
    assert_eq!(app.server.sent().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn quitting_does_not_send_what_the_user_took_back() {
    let app = App::start().await;
    let mut send = std::pin::pin!(app.send(draft(&key("draft")), UndoSendSeconds::S5));
    assert!(futures::poll!(&mut send).is_pending());
    assert!(app.status().await.is_some());
    let undo = app.undo("draft");
    let mut quit = std::pin::pin!(app.scheduled.finish_sends());
    assert!(futures::poll!(&mut quit).is_pending());
    app.run_for(seconds(6)).await;
    let undone = undo.await;
    assert!(app.server.sent().is_empty(), "{undone:?}");
}

/// Connecting and signing in can take long, and until the server is ready nothing can have been sent.
#[tokio::test(start_paused = true)]
async fn a_crash_before_the_server_is_ready_leaves_the_message_to_be_sent() {
    let mut app = App::start().await;
    app.server.connect_for(seconds(20));
    app.crash_after(seconds(10), draft(&key("draft")), UndoSendSeconds::S0)
        .await;
    assert!(app.server.sent().is_empty());
    assert_eq!(
        app.status().await,
        Some(("preparing".to_owned(), None)),
        "it was not handed over"
    );

    app.restart();
    app.run_for(seconds(120)).await;
    assert_eq!(app.server.sent().len(), 1);
    assert!(app.server.looked_for().is_empty());
}
