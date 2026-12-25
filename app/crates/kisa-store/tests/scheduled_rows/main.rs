//! Scheduled mail: sent once, never while its outcome is unknown, and only for its own account.
#![allow(clippy::unwrap_used)]

#[path = "../read_side/support.rs"]
#[allow(dead_code, reason = "shared with the read tests, which use all of it")]
mod support;

use kisa_contracts::{
    AttentionReason, DeliveryState, DraftId, DraftInput, DraftKind, HtmlAndText, OutcomeKind,
    SCHEDULED_PAGE_SIZE, ScheduledKey, ScheduledPageRequest,
};
use kisa_db::Mode;
use kisa_db::rusqlite::ToSql;
use kisa_store::drafts::{list_stashed_drafts, load_draft, save_draft};
use kisa_store::scheduled::delivery::{
    Claim, Claimed, claim_due, list_unanswered, mark_attention, mark_sending, mark_sent,
    next_attempt_at, release, release_all, retry_later, settle_unanswered,
};
use kisa_store::scheduled::outcomes::{list_untold, mark_told};
use kisa_store::scheduled::{
    EditOutcome, EditedMessage, NewSchedule, Restart, ScheduledError, cancel_to_stash,
    discard_scheduled, finish_edit, forget_account_scheduled, list_scheduled_page, load_scheduled,
    read_attention, schedule, send_now,
};
use support::{NOW, ONE, TWO, TestDb, account, accounts};

fn key(account_id: &str, id: &str) -> ScheduledKey {
    ScheduledKey {
        account_id: account(account_id),
        draft_id: DraftId::new(id).unwrap(),
    }
}

fn draft(key: &ScheduledKey) -> DraftInput {
    DraftInput {
        account_id: Some(key.account_id.clone()),
        attachments: Vec::new(),
        bcc: Vec::new(),
        body: HtmlAndText {
            html: "<p>Hello</p>".to_owned(),
            text: "Hello".to_owned(),
        },
        cc: Vec::new(),
        id: key.draft_id.clone(),
        kind: DraftKind::New,
        message_id: None,
        signature: None,
        signature_removed: false,
        subject: "Hello".to_owned(),
        thread_id: None,
        to: vec!["friend@example.com".to_owned()],
    }
}

async fn add(test: &TestDb, key: &ScheduledKey, scheduled_at: i64) -> Result<(), ScheduledError> {
    schedule(
        &test.db,
        NewSchedule {
            key: key.clone(),
            draft: draft(key),
            attachments: Vec::new(),
            scheduled_at,
        },
    )
    .await
    .map(drop)
}

fn edited(key: &ScheduledKey, subject: &str, restart: Option<Restart>) -> EditedMessage {
    EditedMessage {
        draft: DraftInput {
            subject: subject.to_owned(),
            ..draft(key)
        },
        attachments: Vec::new(),
        restart,
    }
}

async fn with_accounts() -> TestDb {
    let test = TestDb::open();
    test.add_account(ONE).await;
    test.add_account(TWO).await;

    test
}

async fn claim(test: &TestDb) -> Option<Claimed> {
    match claim_due(&test.db, Vec::new()).await.unwrap()? {
        Claim::Message(claimed) => Some(claimed),
        Claim::Unreadable(key) => panic!("{key:?} cannot be read"),
    }
}

/// A due message whose server never answered.
async fn unanswered(test: &TestDb, key: &ScheduledKey) -> Claimed {
    add(test, key, NOW).await.unwrap();
    let claimed = claim(test).await.unwrap();
    assert!(
        mark_sending(&test.db, key, &claimed.attempt_id)
            .await
            .unwrap()
    );

    claimed
}

async fn column(test: &TestDb, column: &'static str) -> Option<String> {
    test.db
        .read("Could not check", move |connection| {
            connection.query_row(
                &format!("SELECT CAST({column} AS TEXT) FROM scheduled_messages"),
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn a_message_is_claimed_by_one_attempt_only() {
    let test = TestDb::open_with(Mode::Threads);
    test.add_account(ONE).await;
    add(&test, &key(ONE, "draft"), NOW).await.unwrap();

    let (first, second) = tokio::join!(
        claim_due(&test.db, Vec::new()),
        claim_due(&test.db, Vec::new())
    );

    assert_eq!(
        [first.unwrap(), second.unwrap()].iter().flatten().count(),
        1
    );
}

#[tokio::test]
async fn messages_are_claimed_when_due_in_order() {
    let test = with_accounts().await;
    add(&test, &key(ONE, "later"), NOW + 1).await.unwrap();
    add(&test, &key(ONE, "second"), NOW).await.unwrap();
    add(&test, &key(TWO, "first"), NOW - 1).await.unwrap();

    assert_eq!(claim(&test).await.unwrap().key, key(TWO, "first"));
    assert_eq!(claim(&test).await.unwrap().key, key(ONE, "second"));
    assert_eq!(claim(&test).await, None);
    assert_eq!(next_attempt_at(&test.db).await.unwrap(), Some(NOW + 1));
}

#[tokio::test]
async fn an_attempt_ends_as_sent_once() {
    let test = with_accounts().await;
    let key = key(ONE, "draft");
    let claimed = unanswered(&test, &key).await;
    let attempt = &claimed.attempt_id;

    // Neither a second hand-over nor another attempt's answer.
    assert!(!mark_sending(&test.db, &key, attempt).await.unwrap());
    assert!(!mark_sent(&test.db, &key, "another").await.unwrap());
    assert!(!release(&test.db, &key, attempt, 0).await.unwrap());
    assert!(mark_sent(&test.db, &key, attempt).await.unwrap());
    assert!(!mark_sent(&test.db, &key, attempt).await.unwrap());
    assert_eq!(claim(&test).await, None);
}

#[tokio::test]
async fn a_message_put_off_is_due_again_with_its_history() {
    let test = with_accounts().await;
    let key = key(ONE, "draft");
    let claimed = unanswered(&test, &key).await;

    assert!(
        retry_later(&test.db, &key, &claimed.attempt_id, 1, NOW, NOW - 5)
            .await
            .unwrap()
    );
    let again = claim(&test).await.unwrap();

    assert_eq!(again.attempt_count, 1);
    assert_eq!(again.rate_limit_started_at, Some(NOW - 5));
    assert_eq!(again.rfc_message_id, claimed.rfc_message_id);
    assert_ne!(again.attempt_id, claimed.attempt_id);
}

#[tokio::test]
async fn a_restart_frees_claims_but_never_resends_an_unanswered_message() {
    let mut test = with_accounts().await;
    let sending = key(ONE, "sending");
    let claimed = key(TWO, "claimed");
    unanswered(&test, &sending).await;
    add(&test, &claimed, NOW).await.unwrap();
    claim(&test).await.unwrap();

    test.restart().await;
    release_all(&test.db).await.unwrap();

    assert_eq!(claim(&test).await.unwrap().key, claimed);
    assert_eq!(claim(&test).await, None);
    let unanswered: Vec<ScheduledKey> = list_unanswered(&test.db)
        .await
        .unwrap()
        .into_iter()
        .map(|unanswered| unanswered.key)
        .collect();
    assert_eq!(unanswered, [sending]);
}

#[tokio::test]
async fn a_message_being_sent_cannot_be_changed_and_a_sent_one_is_gone() {
    let test = with_accounts().await;
    let key = key(ONE, "draft");
    add(&test, &key, NOW).await.unwrap();
    let attempt = claim(&test).await.unwrap().attempt_id;
    let refusals = async || {
        let edit = finish_edit(&test.db, &key, edited(&key, "Changed", None));

        [
            load_scheduled(&test.db, &key).await.unwrap_err(),
            edit.await.unwrap_err(),
            cancel_to_stash(&test.db, &key).await.unwrap_err(),
            discard_scheduled(&test.db, &key).await.unwrap_err(),
            send_now(&test.db, &key, true).await.unwrap_err(),
        ]
    };

    assert_eq!(refusals().await, [const { ScheduledError::BeingSent }; 5]);
    assert!(mark_sending(&test.db, &key, &attempt).await.unwrap());
    assert_eq!(refusals().await, [const { ScheduledError::BeingSent }; 5]);
    assert!(mark_sent(&test.db, &key, &attempt).await.unwrap());
    assert_eq!(refusals().await, [const { ScheduledError::Gone }; 5]);
}

#[tokio::test]
async fn an_unknown_outcome_is_sent_again_only_when_the_user_says_so() {
    let test = with_accounts().await;
    let key = key(ONE, "draft");
    let before = unanswered(&test, &key).await;
    assert!(settle_unanswered(&test.db, &key, false).await.unwrap());
    let restart = |allow_possible_duplicate| {
        Some(Restart {
            at: NOW,
            allow_possible_duplicate,
        })
    };

    assert_eq!(claim(&test).await, None);
    assert_eq!(
        send_now(&test.db, &key, false).await,
        Err(ScheduledError::PossibleDuplicate)
    );
    assert_eq!(
        finish_edit(&test.db, &key, edited(&key, "Changed", restart(false))).await,
        Ok(EditOutcome::PossibleDuplicate)
    );
    // Asking changed nothing.
    let (stored, _) = load_scheduled(&test.db, &key).await.unwrap();
    assert_eq!(stored.subject, "Hello");
    assert_eq!(claim(&test).await, None);

    finish_edit(&test.db, &key, edited(&key, "Changed", restart(true)))
        .await
        .unwrap();
    let again = claim(&test).await.unwrap();

    assert_eq!(again.draft.subject, "Changed");
    assert_eq!(again.attempt_count, 0);
    // The copy that may be in sent mail must not be taken for this one.
    assert_ne!(again.rfc_message_id, before.rfc_message_id);
}

#[tokio::test]
async fn saving_an_edit_leaves_the_delivery_as_it_was() {
    let test = with_accounts().await;
    let key = key(ONE, "draft");
    let claimed = unanswered(&test, &key).await;
    retry_later(&test.db, &key, &claimed.attempt_id, 1, NOW + 900, NOW)
        .await
        .unwrap();

    let saved = finish_edit(&test.db, &key, edited(&key, "Changed", None))
        .await
        .unwrap();

    let EditOutcome::Saved { draft, item, .. } = saved else {
        panic!("a message that was put off was not sent");
    };
    assert_eq!(draft.subject, "Changed");
    assert_eq!(item.delivery_state, DeliveryState::Retrying);
    assert_eq!(item.next_attempt_at, Some(NOW + 900));
    assert_eq!(column(&test, "attempt_count").await.unwrap(), "1");
    assert_eq!(
        column(&test, "rfc_message_id").await.unwrap(),
        claimed.rfc_message_id
    );
}

#[tokio::test]
async fn a_scheduled_draft_is_no_stash_until_it_is_cancelled() {
    let test = with_accounts().await;
    let key = key(ONE, "draft");
    save_draft(&test.db, &draft(&key), Vec::new())
        .await
        .unwrap();
    add(&test, &key, NOW).await.unwrap();
    let stashed = async || {
        let drafts = list_stashed_drafts(&test.db, &accounts(&[ONE])).await;

        drafts.unwrap().len()
    };

    assert_eq!(stashed().await, 0);
    assert_eq!(
        add(&test, &key, NOW).await,
        Err(ScheduledError::AlreadyScheduled)
    );
    cancel_to_stash(&test.db, &key).await.unwrap();
    assert_eq!(stashed().await, 1);
    assert_eq!(claim(&test).await, None);
}

#[tokio::test]
async fn the_user_hears_of_an_outcome_until_told_and_a_sent_draft_then_goes() {
    let mut test = with_accounts().await;
    let sent = key(ONE, "sent");
    let failed = key(TWO, "failed");
    let attempt = unanswered(&test, &sent).await.attempt_id;
    mark_sent(&test.db, &sent, &attempt).await.unwrap();
    let attempt = unanswered(&test, &failed).await.attempt_id;
    mark_attention(
        &test.db,
        &failed,
        &attempt,
        AttentionReason::DeliveryRejected,
    )
    .await
    .unwrap();

    test.restart().await;
    let mut untold = list_untold(&test.db).await.unwrap();
    untold.sort_by_key(|outcome| outcome.key.draft_id.as_str().to_owned());
    let [of_failed, of_sent] = &untold[..] else {
        panic!("both outcomes wait");
    };
    assert_eq!(of_failed.kind, OutcomeKind::Attention);
    assert_eq!(of_sent.kind, OutcomeKind::Sent);

    assert_eq!(mark_told(&test.db, of_failed).await.unwrap(), None);
    assert!(mark_told(&test.db, of_sent).await.unwrap().is_some());

    assert_eq!(list_untold(&test.db).await.unwrap(), []);
    let draft_of = async |key: &ScheduledKey| {
        load_draft(&test.db, &key.account_id, &key.draft_id)
            .await
            .unwrap()
    };
    assert_eq!(draft_of(&sent).await, None);
    assert!(draft_of(&failed).await.is_some());
}

#[tokio::test]
async fn telling_of_an_old_outcome_leaves_a_message_that_was_sent_again() {
    let test = with_accounts().await;
    let key = key(ONE, "draft");
    unanswered(&test, &key).await;
    settle_unanswered(&test.db, &key, false).await.unwrap();
    let [old] = &list_untold(&test.db).await.unwrap()[..] else {
        panic!("one outcome waits");
    };
    send_now(&test.db, &key, true).await.unwrap();
    let attempt = claim(&test).await.unwrap().attempt_id;
    mark_sending(&test.db, &key, &attempt).await.unwrap();
    mark_sent(&test.db, &key, &attempt).await.unwrap();

    assert_eq!(mark_told(&test.db, old).await.unwrap(), None);
    assert_eq!(list_untold(&test.db).await.unwrap().len(), 1);
}

#[tokio::test]
async fn another_account_reaches_neither_the_message_nor_its_draft() {
    let test = with_accounts().await;
    let own = key(ONE, "draft");
    let other = key(TWO, "draft");
    add(&test, &own, NOW).await.unwrap();

    assert_eq!(
        discard_scheduled(&test.db, &other).await,
        Err(ScheduledError::Gone)
    );
    let attempt = claim(&test).await.unwrap().attempt_id;
    assert!(!mark_sending(&test.db, &other, &attempt).await.unwrap());
    release(&test.db, &own, &attempt, 0).await.unwrap();
    cancel_to_stash(&test.db, &own).await.unwrap();
    assert_eq!(
        add(&test, &other, NOW).await,
        Err(ScheduledError::AnotherAccount)
    );
    assert_eq!(
        add(&test, &key("gone@example.com", "new"), NOW).await,
        Err(ScheduledError::AccountGone)
    );
}

#[tokio::test]
async fn forgetting_an_account_stops_its_mail_only() {
    let test = with_accounts().await;
    let forgotten = key(ONE, "one");
    let kept = key(TWO, "two");
    let attempt = unanswered(&test, &forgotten).await.attempt_id;
    add(&test, &kept, NOW).await.unwrap();

    assert_eq!(
        forget_account_scheduled(&test.db, &account(ONE))
            .await
            .unwrap(),
        std::slice::from_ref(&forgotten.draft_id)
    );
    assert!(!mark_sent(&test.db, &forgotten, &attempt).await.unwrap());
    assert_eq!(claim(&test).await.unwrap().key, kept);
}

#[tokio::test]
async fn pages_put_attention_first_and_miss_nothing() {
    let test = with_accounts().await;
    let failed = key(ONE, "failed");
    unanswered(&test, &failed).await;
    settle_unanswered(&test.db, &failed, false).await.unwrap();
    // The same time for all, so that only their ids order them.
    for index in 0..SCHEDULED_PAGE_SIZE {
        add(&test, &key(ONE, &format!("a:{index:02}")), NOW - 1)
            .await
            .unwrap();
    }
    add(&test, &key(TWO, "other"), NOW).await.unwrap();
    let page = async |cursor| {
        let request = ScheduledPageRequest {
            account_ids: accounts(&[ONE]),
            cursor,
        };
        let page = list_scheduled_page(&test.db, &request).await.unwrap();
        page.validate().unwrap();
        let ids: Vec<String> = page
            .items
            .iter()
            .map(|item| item.key.draft_id.as_str().to_owned())
            .collect();

        (ids, page.next_cursor)
    };

    let (mut ids, cursor) = page(None).await;
    assert_eq!(ids[0], "failed");
    assert_eq!(ids.len(), SCHEDULED_PAGE_SIZE);
    let (rest, end) = page(cursor).await;
    ids.extend(rest);

    let expected: Vec<String> = std::iter::once("failed".to_owned())
        .chain((0..SCHEDULED_PAGE_SIZE).map(|index| format!("a:{index:02}")))
        .collect();
    assert_eq!(ids, expected);
    assert_eq!(end, None);
    let attention = read_attention(&test.db, &accounts(&[ONE, TWO]))
        .await
        .unwrap();
    assert_eq!((attention.count, attention.has_scheduled_mail), (1, true));
}

#[tokio::test]
async fn one_unreadable_attachment_does_not_hide_the_list() {
    let test = with_accounts().await;
    add(&test, &key(ONE, "draft"), NOW).await.unwrap();
    let stored = r#"[{"filename":"notes.txt","mediaType":"text/plain"},7]"#;
    test.execute(
        "UPDATE mail_drafts SET attachments = ?1",
        [Box::new(stored) as Box<dyn ToSql + Send>],
    )
    .await;

    let page = list_scheduled_page(
        &test.db,
        &ScheduledPageRequest {
            account_ids: accounts(&[ONE]),
            cursor: None,
        },
    )
    .await
    .unwrap();

    assert_eq!(page.items[0].attachments.len(), 1);
}
