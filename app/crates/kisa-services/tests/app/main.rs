//! What the parts of the app do together: starting and quitting, accounts kept apart, and what
//! notifications may do.

mod sharing;
mod support;

use std::sync::Arc;

use kisa_contracts::{
    AttachmentRequest, BulkOperation, BulkRequest, DraftId, DraftInput, DraftKind, HtmlAndText,
    KisaEvent, KisaService, NotificationChoice, NotificationTarget, OutcomeIntent, OutcomeKind,
    SaveOutcome, ScheduledKey, SendResult, StartupReply, ThreadSummary, WindowId, fallback,
};
use kisa_demo::server::{Command, Failure};
use support::{App, GMAIL, STUDIO, WINDOW, account_id, key_of};

const UNREAD_FROM_STUDIO: &str = "Contract for the spring campaign";
const WITH_CODE: &str = "Your Nordwind Air sign-in code";

fn any(_: &ThreadSummary) -> bool {
    true
}

fn sends(app: &App, account: &str) -> usize {
    app.server(account)
        .commands()
        .iter()
        .filter(|command| matches!(command, Command::Send { .. }))
        .count()
}

fn new_draft() -> DraftInput {
    DraftInput {
        account_id: Some(account_id(STUDIO)),
        attachments: Vec::new(),
        bcc: Vec::new(),
        body: HtmlAndText {
            html: "<p>Hi</p>".to_owned(),
            text: "Hi".to_owned(),
        },
        cc: Vec::new(),
        id: DraftId::new("draft").expect("an id"),
        kind: DraftKind::New,
        message_id: None,
        signature: None,
        signature_removed: false,
        subject: "Hello".to_owned(),
        thread_id: None,
        to: vec!["friend@example.com".to_owned()],
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn mail_is_there_again_after_a_restart() {
    let app = App::start().await;
    let before = app.thread(STUDIO, UNREAD_FROM_STUDIO, any).await;
    app.kisa.shut_down().await;

    let again = App::open(Arc::clone(&app.profile));
    drop(app);
    // The accounts are connected already, which must not stop the start.
    assert!(matches!(
        again.start_app().await,
        StartupReply::Ready { .. }
    ));

    let accounts = again
        .ask(|kisa, done| kisa.list_accounts(done))
        .await
        .expect("accounts are listed");
    assert_eq!(accounts.len(), 4);
    let after = again.thread(STUDIO, UNREAD_FROM_STUDIO, any).await;
    assert_eq!(key_of(&after), key_of(&before));
}

#[tokio::test(flavor = "multi_thread")]
async fn disconnecting_an_account_leaves_the_others_alone() {
    let app = App::start().await;
    app.thread(STUDIO, UNREAD_FROM_STUDIO, any).await;
    app.thread(GMAIL, WITH_CODE, any).await;

    let left = app
        .ask(|kisa, done| kisa.disconnect_account(account_id(GMAIL), done))
        .await
        .expect("it is disconnected");

    assert!(
        left.iter()
            .all(|account| account.account_id != account_id(GMAIL))
    );
    assert_eq!(left.len(), 3);
    assert!(app.inbox(GMAIL).await.is_empty());
    assert!(!app.inbox(STUDIO).await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_waiting_for_undo_is_sent_once_when_the_app_quits() {
    let app = App::start().await;
    app.thread(STUDIO, UNREAD_FROM_STUDIO, any).await;
    app.server(STUDIO).record_commands();
    let draft = new_draft();
    app.ask(|kisa, done| kisa.save_draft(WINDOW, draft.clone(), done))
        .await
        .expect("it is saved");

    // Joined in order: the message is held before quitting begins.
    let (sent, ()) = tokio::join!(
        app.ask(|kisa, done| kisa.send_draft(WINDOW, draft, done)),
        async {
            // A draft on its way out is not listed.
            while !app
                .ask(|kisa, done| {
                    kisa.list_stashed_drafts(WINDOW, vec![account_id(STUDIO)], done);
                })
                .await
                .expect("drafts are listed")
                .is_empty()
            {}
            assert_eq!(sends(&app, STUDIO), 0);
            app.kisa.shut_down().await;
        }
    );

    assert!(matches!(sent, Ok(SendResult::Sent { .. })));
    assert_eq!(sends(&app, STUDIO), 1);
}

/// The user acts and closes Kisa in the same moment: nothing of it has begun when quitting does.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_asked_for_right_before_quitting_is_lost() {
    let app = App::start().await;
    let threads = vec![
        key_of(&app.thread(STUDIO, UNREAD_FROM_STUDIO, any).await),
        key_of(&app.thread(GMAIL, WITH_CODE, any).await),
    ];
    app.server(STUDIO).record_commands();
    let request = BulkRequest {
        is_undo: false,
        operation: BulkOperation::MoveToSpam,
        threads: threads.clone(),
    };
    let sent = new_draft();
    let kept = DraftInput {
        id: DraftId::new("kept").expect("an id"),
        ..new_draft()
    };

    app.kisa.bulk_mutate_threads(request, Box::new(|_| ()));
    app.kisa.send_draft(WINDOW, sent, Box::new(|_| ()));
    app.kisa.save_draft(WINDOW, kept, Box::new(|_| ()));
    app.kisa.shut_down().await;

    assert_eq!(sends(&app, STUDIO), 1);
    let again = App::open(Arc::clone(&app.profile));
    drop(app);
    assert!(matches!(
        again.start_app().await,
        StartupReply::Ready { .. }
    ));
    let drafts = again
        .ask(|kisa, done| kisa.list_stashed_drafts(WINDOW, vec![account_id(STUDIO)], done))
        .await
        .expect("drafts are listed");
    assert_eq!(drafts.len(), 1);

    for thread in &threads {
        // Whether it was made before the end or is made after the start.
        while again
            .inbox(thread.account_id.as_str())
            .await
            .iter()
            .any(|listed| key_of(listed) == *thread)
        {
            tokio::task::yield_now().await;
        }
    }

    again.kisa.shut_down().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_closed_window_gets_nothing_more() {
    let app = App::start().await;
    let window = WindowId(7);
    app.kisa.window_closed(window);

    let refused = app
        .ask(|kisa, done| kisa.list_stashed_drafts(window, vec![account_id(STUDIO)], done))
        .await;

    assert_eq!(refused, Err(fallback::WINDOW_UNKNOWN.into()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_code_is_copied_once_and_only_then_is_its_mail_read() {
    let app = App::start().await;
    let thread = app
        .thread(GMAIL, WITH_CODE, |thread| {
            thread.is_unread && thread.has_one_time_code
        })
        .await;
    let target = NotificationTarget::OneTimeCode(key_of(&thread));

    app.desktop.state().refuses_copies = true;
    app.activate("first", NotificationChoice::Click, target.clone());
    app.desktop
        .until(|state| {
            state
                .notifications
                .iter()
                .any(|shown| shown.title == "Could not copy one-time code" && shown.silent)
        })
        .await;
    assert!(app.thread(GMAIL, WITH_CODE, any).await.is_unread);

    app.desktop.state().refuses_copies = false;
    // A system may report one click twice.
    app.activate("second", NotificationChoice::Click, target.clone());
    app.activate("second", NotificationChoice::Click, target);
    app.thread(GMAIL, WITH_CODE, |thread| !thread.is_unread)
        .await;

    let state = app.desktop.state();
    assert_eq!(state.copied.len(), 1);
    assert!(
        state
            .notifications
            .iter()
            .all(|shown| !shown.title.contains(&state.copied[0])
                && !shown.body.contains(&state.copied[0]))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_notifications_buttons_act_on_its_own_conversation() {
    let app = App::start().await;
    let thread = app
        .thread(STUDIO, UNREAD_FROM_STUDIO, |thread| thread.is_unread)
        .await;
    let unread = |threads: Vec<ThreadSummary>| {
        threads
            .into_iter()
            .filter(|thread| thread.is_unread)
            .count()
    };
    let before = unread(app.inbox(STUDIO).await);

    app.activate(
        "read",
        NotificationChoice::MarkAsRead,
        NotificationTarget::Thread(key_of(&thread)),
    );
    app.thread(STUDIO, UNREAD_FROM_STUDIO, |thread| !thread.is_unread)
        .await;
    assert_eq!(unread(app.inbox(STUDIO).await), before - 1);

    app.desktop.state().refuses_windows = true;
    app.activate(
        "open",
        NotificationChoice::Open,
        NotificationTarget::Thread(key_of(&thread)),
    );
    app.desktop.until(|state| state.focused_main == 1).await;
    assert_eq!(app.desktop.state().opened_threads, [key_of(&thread)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_clicked_outcome_waits_for_the_window_that_shows_it() {
    let app = App::start().await;
    let key = ScheduledKey {
        account_id: account_id(STUDIO),
        draft_id: DraftId::new("draft").expect("an id"),
    };
    let target = NotificationTarget::Scheduled {
        key: key.clone(),
        kind: OutcomeKind::Attention,
    };
    let opens = || {
        app.events
            .seen()
            .into_iter()
            .filter(|event| {
                *event
                    == KisaEvent::ScheduledOutcome {
                        key: key.clone(),
                        intent: OutcomeIntent::Open,
                        kind: OutcomeKind::Attention,
                    }
            })
            .count()
    };

    app.activate("one", NotificationChoice::Click, target.clone());
    app.activate("two", NotificationChoice::Click, target);
    app.desktop.until(|state| state.focused_main == 2).await;
    assert_eq!(opens(), 0);

    app.ask(|kisa, done| kisa.set_scheduled_outcome_readiness(WINDOW, true, done))
        .await
        .expect("it is ready");
    assert_eq!(opens(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_attachment_is_downloaded_only_once_the_user_chose_where_to() {
    let app = App::start().await;
    let thread = app
        .thread(STUDIO, UNREAD_FROM_STUDIO, |thread| {
            !thread.attachments.is_empty()
        })
        .await;
    let attachment = thread.attachments[0].clone();
    let request = AttachmentRequest {
        account_id: account_id(STUDIO),
        attachment_id: attachment.attachment_id.clone().expect("it can be fetched"),
        message_id: attachment.message_id.clone(),
        part_id: attachment.part_id.clone(),
    };
    app.server(STUDIO).record_commands();
    let downloads = || {
        app.server(STUDIO)
            .commands()
            .iter()
            .filter(|command| matches!(command, Command::FetchSection { .. }))
            .count()
    };

    let cancelled = app
        .ask(|kisa, done| kisa.save_attachment(WINDOW, request.clone(), done))
        .await;
    assert_eq!(cancelled, Ok(SaveOutcome::Cancelled));
    assert_eq!(downloads(), 0);

    let path = app.profile.directory.path().join("saved.pdf");
    app.desktop.state().save_to = Some(path.clone());
    let saved = app
        .ask(|kisa, done| kisa.save_attachment(WINDOW, request, done))
        .await;
    assert_eq!(saved, Ok(SaveOutcome::Saved));
    assert_eq!(downloads(), 1);
    assert!(
        std::fs::read(path)
            .expect("it is there")
            .starts_with(b"%PDF")
    );
}

/// However many wait in line, for an account that is offline.
#[tokio::test(flavor = "multi_thread")]
async fn quitting_waits_until_every_change_is_saved() {
    let app = App::start().await;
    let last = key_of(&app.thread(STUDIO, UNREAD_FROM_STUDIO, any).await);
    let other = key_of(&app.thread(GMAIL, WITH_CODE, any).await);
    let server = app.server(GMAIL);
    server.drop_connections();
    server.fail_commands(|_| Some(Failure::Dropped));

    for n in 0..1100 {
        app.kisa
            .set_thread_read_state(other.clone(), n % 2 == 0, Box::new(|_| {}));
    }

    app.kisa.trash_thread(last.clone(), Box::new(|_| {}));
    app.kisa.shut_down().await;

    let again = App::open(Arc::clone(&app.profile));
    drop(app);
    assert!(matches!(
        again.start_app().await,
        StartupReply::Ready { .. }
    ));
    // Carried out after what is left of the last run.
    again
        .ask(|kisa, done| kisa.set_thread_read_state(last.clone(), false, done))
        .await
        .expect("the account is online");
    let inbox = again.inbox(STUDIO).await;
    again.kisa.shut_down().await;
    assert!(inbox.iter().all(|thread| key_of(thread) != last));
}
