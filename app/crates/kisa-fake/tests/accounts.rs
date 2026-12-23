//! Two accounts with the same thread and message ids never touch each other's mail.

mod support;

use kisa_contracts::{
    BulkOperation, KisaEvent, KisaService, LabelId, Mailbox, ThreadListChange, ThreadLoadRequest,
    TrustedImageSender,
};
use kisa_fake::{FakeKisaService, Scenario};
use support::*;

const FIRST: &str = "ada@first.example";
const SECOND: &str = "ada@second.example";

fn thread(service: &FakeKisaService, address: &str) -> kisa_contracts::MailThread {
    get(|done| {
        service.load_thread(
            ThreadLoadRequest {
                key: key(address, "thread-1"),
                cached_only: true,
            },
            done,
        );
    })
}

#[test]
fn a_change_reaches_one_account_only() {
    let service = FakeKisaService::with(Scenario::CollidingAccounts);
    let events = Events::of(&service);
    let (first, second) = (key(FIRST, "thread-1"), key(SECOND, "thread-1"));
    let untouched = listed(&service, SECOND, Mailbox::Inbox);

    for operation in [
        BulkOperation::SetReadState { is_unread: false },
        BulkOperation::SetLabel {
            applied: true,
            label_id: LabelId::new("u:Projects").expect("a label id"),
        },
        BulkOperation::Trash,
        BulkOperation::DeleteForever,
    ] {
        act(&service, &first, operation);
        assert_eq!(listed(&service, SECOND, Mailbox::Inbox), untouched);
    }

    assert!(!is_in(&service, &first, Mailbox::Trash));
    assert_eq!(thread(&service, SECOND).subject, "Subject 1 of Ada Second");
    assert!(is_in(&service, &second, Mailbox::Inbox));

    let named: Vec<_> = events
        .take()
        .into_iter()
        .filter_map(|event| match event {
            KisaEvent::ThreadListUpdated { changes } => Some(changes),
            _ => None,
        })
        .flatten()
        .map(|change| match change {
            ThreadListChange::Upsert(summary) => summary.account_id,
            ThreadListChange::Remove(key) => key.account_id,
        })
        .collect();
    assert!(!named.is_empty());
    assert!(named.iter().all(|named| *named == account(FIRST)));
}

#[test]
fn reading_stays_within_the_accounts_asked_for() {
    let service = FakeKisaService::with(Scenario::CollidingAccounts);

    assert_eq!(thread(&service, FIRST).subject, "Subject 1 of Ada First");
    assert_eq!(thread(&service, SECOND).subject, "Subject 1 of Ada Second");

    let found = search(&service, &[FIRST], "subject");
    assert_eq!(found.len(), 4);
    assert!(found.iter().all(|key| key.account_id == account(FIRST)));
    assert_eq!(search(&service, &[FIRST, SECOND], "subject").len(), 8);
}

#[test]
fn disconnecting_deletes_one_account_and_all_it_had() {
    let service = FakeKisaService::with(Scenario::CollidingAccounts);

    for address in [FIRST, SECOND] {
        let sender = TrustedImageSender {
            account_id: account(address),
            sender_email: "sender-1@sample.example".into(),
        };
        get(|done| service.trust_image_sender(sender, done));
        get(|done| {
            service.save_draft(
                WINDOW,
                draft(address, &format!("of-{address}"), "Plan"),
                done,
            );
        });
    }

    let left = get(|done| service.disconnect_account(account(FIRST), done));

    assert_eq!(left.len(), 1);
    assert_eq!(left[0].account_id, account(SECOND));
    assert!(listed(&service, FIRST, Mailbox::Inbox).is_empty());
    assert!(search(&service, &[FIRST], "subject").is_empty());
    assert!(stash(&service, FIRST).is_empty());
    let trusted = get(|done| service.list_trusted_image_senders(done));
    assert_eq!(trusted.len(), 1);
    assert_eq!(trusted[0].account_id, account(SECOND));

    assert_eq!(listed(&service, SECOND, Mailbox::Inbox).len(), 4);
    assert_eq!(stash(&service, SECOND).len(), 1);
}
