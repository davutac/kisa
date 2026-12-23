//! Scheduled mail leaves at its time and never twice without the user's word.

mod support;

use std::time::Duration;

use kisa_contracts::{
    AttentionReason, DeliveryState, KisaService, ScheduleRequest, ScheduledEditAction,
    ScheduledEditResult, ScheduledKey, ScheduledPageRequest, ScheduledSummary,
};
use kisa_fake::{FakeKisaService, Scenario};
use support::*;

const ADDRESS: &str = "maya@fernhill.example";
const SUBJECT: &str = "Plan";
const HOUR: Duration = Duration::from_secs(3600);

fn schedule(service: &FakeKisaService) -> ScheduledKey {
    let draft = draft(ADDRESS, "scheduled", SUBJECT);
    let key = ScheduledKey {
        account_id: account(ADDRESS),
        draft_id: draft.id.clone(),
    };
    let request = ScheduleRequest {
        key: key.clone(),
        draft,
        scheduled_at: service.now() + 3_600_000,
    };
    get(|done| service.schedule_mail(WINDOW, request, done));
    key
}

fn rows(service: &FakeKisaService) -> Vec<ScheduledSummary> {
    let request = ScheduledPageRequest {
        account_ids: vec![account(ADDRESS)],
        cursor: None,
    };
    get(|done| service.list_scheduled_mail_page(request, done)).items
}

fn sent(service: &FakeKisaService) -> usize {
    sent_with(service, ADDRESS, SUBJECT)
}

#[test]
fn it_leaves_once_at_its_time() {
    let service = FakeKisaService::with(Scenario::Reference);
    schedule(&service);
    service.advance(HOUR - Duration::from_secs(1));
    assert_eq!((sent(&service), rows(&service).len()), (0, 1));

    service.advance(Duration::from_secs(1));
    service.advance(HOUR * 48);
    assert_eq!((sent(&service), rows(&service).len()), (1, 0));
}

#[test]
fn taken_back_to_the_stash_it_does_not_leave() {
    let service = FakeKisaService::with(Scenario::Reference);
    let key = schedule(&service);
    get(|done| service.cancel_scheduled_mail_to_stash(key.clone(), done));
    service.advance(HOUR * 2);

    assert_eq!(sent(&service), 0);
    assert_eq!(stash(&service, ADDRESS), [key.draft_id]);
}

#[test]
fn a_new_time_replaces_the_old_one() {
    let service = FakeKisaService::with(Scenario::Reference);
    let key = schedule(&service);
    let action = ScheduledEditAction::Reschedule {
        allow_possible_duplicate: false,
        draft: draft(ADDRESS, "scheduled", SUBJECT),
        scheduled_at: service.now() + 3 * 3_600_000,
    };
    get(|done| service.finish_scheduled_mail_edit(WINDOW, key, action, done));

    service.advance(HOUR * 2);
    assert_eq!(sent(&service), 0);
    service.advance(HOUR);
    assert_eq!(sent(&service), 1);
}

#[test]
fn without_a_connection_it_waits() {
    let service = FakeKisaService::with(Scenario::Reference);
    schedule(&service);
    service.set_offline(true);
    service.advance(HOUR * 2);
    assert_eq!((sent(&service), rows(&service).len()), (0, 1));

    service.set_offline(false);
    service.advance(HOUR);
    assert_eq!((sent(&service), rows(&service).len()), (1, 0));
}

#[test]
fn one_that_may_have_been_sent_goes_again_only_when_allowed() {
    let service = FakeKisaService::with(Scenario::Reference);
    let key = schedule(&service);
    service.fail_next_scheduled_delivery(AttentionReason::OutcomeUnknown);
    service.advance(HOUR * 2);
    assert_eq!(rows(&service)[0].delivery_state, DeliveryState::Attention);

    let send_now = |allow_possible_duplicate| ScheduledEditAction::SendNow {
        allow_possible_duplicate,
        draft: draft(ADDRESS, "scheduled", SUBJECT),
    };
    assert!(ask(|done| service.send_scheduled_mail_now(key.clone(), false, done)).is_err());
    assert_eq!(
        get(|done| {
            service.finish_scheduled_mail_edit(WINDOW, key.clone(), send_now(false), done);
        }),
        ScheduledEditResult::PossibleDuplicate
    );
    assert_eq!(sent(&service), 0);

    get(|done| service.finish_scheduled_mail_edit(WINDOW, key, send_now(true), done));
    service.advance(HOUR);
    assert_eq!((sent(&service), rows(&service).len()), (1, 0));
}
