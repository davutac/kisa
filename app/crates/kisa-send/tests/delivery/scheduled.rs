use std::time::Duration;

use kisa_contracts::{
    AttentionReason, DraftInput, OutcomeKind, ScheduleRequest, ScheduledEditAction,
    ScheduledEditResult,
};
use kisa_db::Lane;
use kisa_send::scheduled::{DeliveryFailure, SentLookup};
use kisa_store::drafts::load_draft;
use tokio_util::sync::CancellationToken;

use crate::support::{App, MINUTE, NOW, WINDOW, draft, key};

const DEFERRED: DeliveryFailure = DeliveryFailure::Deferred { retry_after: None };

fn minutes(minutes: u64) -> Duration {
    Duration::from_secs(minutes * 60)
}

fn needs(reason: AttentionReason) -> Option<(String, Option<String>)> {
    Some(("attention".to_owned(), Some(reason.as_str().to_owned())))
}

fn status(status: &str) -> Option<(String, Option<String>)> {
    Some((status.to_owned(), None))
}

#[tokio::test(start_paused = true)]
async fn a_message_goes_out_once_when_it_is_due_and_not_before() {
    let app = App::start().await;
    app.schedule("draft", 10 * MINUTE).await;

    let wakes = async {
        for _ in 0..40 {
            tokio::time::sleep(minutes(1)).await;
            app.scheduled.wake();
        }
    };
    tokio::join!(app.run_for(minutes(60)), wakes);

    assert_eq!(app.server.sent_at(), [10]);
    assert_eq!(app.server.outcomes(), [OutcomeKind::Sent]);
    assert_eq!(app.status().await, None);
    let key = key("draft");
    let left = load_draft(&app.db, &key.account_id, &key.draft_id).await;
    assert_eq!(left.expect("drafts are read"), None);
}

#[tokio::test(start_paused = true)]
async fn a_message_scheduled_while_the_worker_waits_is_not_missed() {
    let app = App::start().await;

    let schedule = async {
        tokio::time::sleep(minutes(5)).await;
        app.schedule("draft", MINUTE).await;
    };
    tokio::join!(app.run_for(minutes(10)), schedule);

    assert_eq!(app.server.sent_at(), [6]);
}

#[tokio::test(start_paused = true)]
async fn a_message_put_off_is_tried_less_and_less_often_for_a_day() {
    let app = App::start().await;
    app.server.always_fail(DEFERRED);
    app.schedule("draft", MINUTE).await;

    app.run_for(minutes(3 * 24 * 60)).await;

    let sent_at = app.server.sent_at();
    let waits: Vec<i64> = sent_at.windows(2).map(|pair| pair[1] - pair[0]).collect();
    assert_eq!(waits[..8], [1, 2, 4, 8, 16, 32, 60, 60]);
    assert_eq!(sent_at.last(), Some(&(1 + 24 * 60)));
    assert_eq!(
        app.status().await,
        needs(AttentionReason::RateLimitExhausted)
    );
    assert_eq!(app.server.outcomes(), [OutcomeKind::Attention]);
}

#[tokio::test(start_paused = true)]
async fn a_server_that_names_a_longer_wait_gets_it() {
    let app = App::start().await;
    app.server.answer(Err(DeliveryFailure::Deferred {
        retry_after: Some(minutes(45)),
    }));
    app.schedule("draft", MINUTE).await;

    app.run_for(minutes(60)).await;

    assert_eq!(app.server.sent_at(), [1, 46]);
}

#[tokio::test(start_paused = true)]
async fn an_unanswered_message_is_looked_for_and_never_sent_again() {
    for (lookup, outcome, left) in [
        (SentLookup::Found, OutcomeKind::Sent, None),
        (
            SentLookup::Missing,
            OutcomeKind::Attention,
            needs(AttentionReason::OutcomeUnknown),
        ),
    ] {
        let app = App::start().await;
        app.server.answer(Err(DeliveryFailure::Unknown));
        app.server.find(SentLookup::Later { retry_after: None });
        app.server.find(lookup);
        app.schedule("draft", MINUTE).await;

        app.run_for(minutes(3 * 24 * 60)).await;

        let sent = app.server.sent();
        assert_eq!(sent.len(), 1);
        let looked_for = app.server.looked_for();
        // Not before the server has had time to file it.
        assert!(looked_for[0].0 >= NOW + MINUTE + 30_000);
        assert_eq!(looked_for.len(), 2);
        assert_eq!(sent[0].message_id.as_ref(), Some(&looked_for[0].1));
        assert_eq!(app.server.outcomes(), [outcome]);
        assert_eq!(app.status().await, left);
    }
}

#[tokio::test(start_paused = true)]
async fn a_send_a_crash_cut_short_is_looked_for_at_the_next_start() {
    let app = App::start().await;
    app.server.take(minutes(5));
    app.schedule("draft", MINUTE).await;
    // Dropped in the middle, as when the process ends.
    let cut_short = tokio::time::timeout(minutes(3), app.run_for(minutes(60))).await;
    assert!(cut_short.is_err());
    assert_eq!(app.status().await, status("sending"));

    app.server.find(SentLookup::Found);
    app.run_for(minutes(60)).await;

    assert_eq!(app.server.sent().len(), 1);
    assert_eq!(app.server.outcomes(), [OutcomeKind::Sent]);
}

#[tokio::test(start_paused = true)]
async fn stopping_waits_for_the_answer_to_a_message_on_its_way() {
    let app = App::start().await;
    app.server.take(minutes(5));
    app.schedule("draft", MINUTE).await;
    app.schedule("next", 4 * MINUTE).await;

    app.run_for(minutes(3)).await;

    assert_eq!(app.server.outcomes(), [OutcomeKind::Sent]);
    // And nothing else is begun.
    assert_eq!(app.server.sent().len(), 1);
    assert_eq!(app.status().await, status("scheduled"));
}

#[tokio::test(start_paused = true)]
async fn nothing_is_tried_offline_and_a_message_overdue_by_days_still_goes_out() {
    let app = App::start().await;
    app.server.set_offline(true);
    app.schedule("draft", MINUTE).await;

    app.run_for(minutes(3 * 24 * 60)).await;
    assert_eq!(app.server.sent_at(), [0; 0]);
    assert_eq!(app.status().await, status("scheduled"));

    app.server.set_offline(false);
    app.run_for(minutes(1)).await;
    assert_eq!(app.server.sent().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_refused_message_waits_for_the_user() {
    let app = App::start().await;
    app.server.answer(Err(DeliveryFailure::Refused(
        AttentionReason::DeliveryRejected,
    )));
    app.schedule("draft", MINUTE).await;

    app.run_for(minutes(24 * 60)).await;

    assert_eq!(app.server.sent().len(), 1);
    assert_eq!(app.status().await, needs(AttentionReason::DeliveryRejected));
    app.scheduled
        .send_now(&key("draft"), false)
        .await
        .expect("it was not sent, so there is nothing to confirm");
    app.run_for(minutes(1)).await;
    assert_eq!(app.server.sent().len(), 2);
    assert_eq!(
        app.server.outcomes(),
        [OutcomeKind::Attention, OutcomeKind::Sent]
    );
}

#[tokio::test(start_paused = true)]
async fn what_was_attached_is_sent_though_the_file_is_gone() {
    let app = App::start().await;
    let (path, attachment) = app.attach("notes.txt", "as scheduled");
    let input = DraftInput {
        attachments: vec![attachment],
        ..draft(&key("draft"))
    };
    app.schedule_draft(input, MINUTE).await;
    std::fs::remove_file(path).expect("the user deletes the file");

    app.run_for(minutes(5)).await;

    let sent = app.server.sent();
    assert_eq!(sent[0].attachments.len(), 1);
    assert_eq!(&*sent[0].attachments[0].bytes, b"as scheduled");
    assert_eq!(copies(&app), 0);
}

#[tokio::test(start_paused = true)]
async fn a_copy_that_was_changed_is_not_sent() {
    let app = App::start().await;
    let (_, attachment) = app.attach("notes.txt", "as scheduled");
    let input = DraftInput {
        attachments: vec![attachment],
        ..draft(&key("draft"))
    };
    app.schedule_draft(input, MINUTE).await;
    let copy = copy_paths(&app).remove(0);
    std::fs::write(copy, "something else").expect("the copy is changed");

    app.run_for(minutes(5)).await;

    assert_eq!(app.server.sent().len(), 0);
    assert_eq!(
        app.status().await,
        needs(AttentionReason::AttachmentChanged)
    );
}

#[tokio::test(start_paused = true)]
async fn a_message_that_could_not_be_sent_is_not_scheduled() {
    let app = App::start().await;
    let schedule = async |draft: DraftInput, scheduled_at| {
        let request = ScheduleRequest {
            key: key("draft"),
            draft,
            scheduled_at,
        };

        app.scheduled
            .schedule(WINDOW, request)
            .await
            .expect_err("it cannot be sent")
            .message()
            .to_owned()
    };
    let later = NOW + MINUTE;
    let valid = draft(&key("draft"));

    assert_eq!(
        schedule(valid.clone(), app.now()).await,
        "Choose a future time for this scheduled email"
    );
    let nobody = DraftInput {
        to: Vec::new(),
        ..valid.clone()
    };
    assert_eq!(
        schedule(nobody, later).await,
        "Add at least one recipient before scheduling"
    );
    let invalid = DraftInput {
        cc: vec!["not an address".to_owned()],
        ..valid.clone()
    };
    assert_eq!(
        schedule(invalid, later).await,
        "Invalid recipient address: not an address"
    );
    assert_eq!(
        schedule(draft(&key("another")), later).await,
        "The scheduled draft does not match its account"
    );
    assert_eq!(app.status().await, None);
}

#[tokio::test(start_paused = true)]
async fn an_editor_older_than_an_unknown_outcome_has_to_ask_first() {
    let app = App::start().await;
    app.server.answer(Err(DeliveryFailure::Unknown));
    app.schedule("draft", MINUTE).await;
    app.scheduled
        .begin_edit(WINDOW, &key("draft"))
        .await
        .expect("it can be edited");
    app.run_for(minutes(5)).await;
    let send = async |allow_possible_duplicate| {
        let action = ScheduledEditAction::SendNow {
            allow_possible_duplicate,
            draft: draft(&key("draft")),
        };

        app.scheduled
            .finish_edit(WINDOW, &key("draft"), action)
            .await
            .expect("it is answered")
    };

    assert_eq!(send(false).await, ScheduledEditResult::PossibleDuplicate);
    app.run_for(minutes(5)).await;
    assert_eq!(app.server.sent().len(), 1);

    assert_eq!(send(true).await, ScheduledEditResult::Finished);
    app.run_for(minutes(5)).await;
    let sent = app.server.sent();
    assert_eq!(sent.len(), 2);
    assert_ne!(sent[0].message_id, sent[1].message_id);
}

#[tokio::test(start_paused = true)]
async fn a_worker_told_to_stop_before_it_starts_sends_nothing() {
    let app = App::start().await;
    app.schedule("draft", 1).await;
    tokio::time::sleep(minutes(1)).await;
    let stop = CancellationToken::new();
    stop.cancel();

    app.scheduled.run(&*app.server, &*app.server, &stop).await;

    assert_eq!(app.server.sent().len(), 0);
    assert_eq!(app.status().await, status("scheduled"));
}

fn copy_paths(app: &App) -> Vec<std::path::PathBuf> {
    let Ok(directories) = std::fs::read_dir(app.files.path().join("attachments/drafts")) else {
        return Vec::new();
    };

    directories
        .flatten()
        .flat_map(|directory| std::fs::read_dir(directory.path()).expect("a folder"))
        .map(|file| file.expect("a file").path())
        .collect()
}

fn copies(app: &App) -> usize {
    copy_paths(app).len()
}

#[tokio::test(start_paused = true)]
async fn files_kept_in_another_profile_are_copied_before_that_profile_goes() {
    let app = App::start().await;
    let (_, attachment) = app.attach("notes.txt", "the notes");
    app.schedule_draft(
        DraftInput {
            attachments: vec![attachment],
            ..draft(&key("draft"))
        },
        10 * MINUTE,
    )
    .await;
    // The database moves to a profile of its own, as an import does it.
    let profile = kisa_files::canonicalize(app.files.path()).expect("the profile");
    let moved = profile.join("other-profile");
    let kept = profile.join("attachments");
    std::fs::rename(&kept, &moved).expect("moved");
    let (from, to) = (kept.display().to_string(), moved.display().to_string());
    app.db
        .write(Lane::Foreground, "Could not move", move |transaction, _| {
            // They are kept as JSON, which writes the backslashes of Windows twice.
            transaction.execute(
                "UPDATE mail_drafts SET attachments = replace(
                    attachments, trim(json_quote(?1), '\"'), trim(json_quote(?2), '\"')
                )",
                [from, to],
            )
        })
        .await
        .expect("the paths change");

    app.drafts.copy_scheduled_files().await.expect("copied");
    app.drafts
        .delete_orphaned_files()
        .await
        .expect("cleaned up");
    std::fs::remove_dir_all(&moved).expect("removed");
    app.run_for(minutes(11)).await;

    let sent = app.server.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(&*sent[0].attachments[0].bytes, b"the notes");
}
