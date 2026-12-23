//! What happens to conversations, and that each change can be taken back.

mod support;

use kisa_contracts::{BulkOperation, BulkRequest, KisaService, LabelId, Mailbox, ThreadKey};
use kisa_fake::{FakeKisaService, Scenario};
use kisa_mail::ids::SystemLabel;
use support::*;

const GENERIC: &str = "maya@fernhill.example";
const GMAIL: &str = "maya.lindqvist@gmail.example";

/// A received conversation of the inbox with a label or star to lose.
fn some_thread(service: &FakeKisaService, address: &str) -> ThreadKey {
    listed(service, address, Mailbox::Inbox)
        .iter()
        .find(|thread| thread.labels.len() > 2)
        .expect("a labelled conversation")
        .key()
}

fn labels(service: &FakeKisaService, key: &ThreadKey, place: Mailbox) -> Vec<String> {
    listed(service, key.account_id.as_str(), place)
        .into_iter()
        .find(|thread| thread.thread_id == key.thread_id)
        .expect("the conversation to be listed")
        .labels
}

fn in_inbox(applied: bool) -> BulkOperation {
    BulkOperation::SetLabel {
        applied,
        label_id: LabelId::from(SystemLabel::Inbox),
    }
}

#[test]
fn undo_puts_a_conversation_back_as_it_was() {
    let service = FakeKisaService::with(Scenario::Reference);

    for address in [GENERIC, GMAIL] {
        let key = some_thread(&service, address);
        let before = labels(&service, &key, Mailbox::Inbox);

        for (away, back, place) in [
            (in_inbox(false), in_inbox(true), None),
            (
                BulkOperation::Trash,
                BulkOperation::MoveToInbox,
                Some(Mailbox::Trash),
            ),
            (
                BulkOperation::MoveToSpam,
                BulkOperation::MoveToInbox,
                Some(Mailbox::Spam),
            ),
        ] {
            act(&service, &key, away);
            assert!(!is_in(&service, &key, Mailbox::Inbox));

            if let Some(place) = place {
                assert!(is_in(&service, &key, place));
            }

            act(&service, &key, back);
            assert_eq!(labels(&service, &key, Mailbox::Inbox), before, "{address}");
        }
    }
}

#[test]
fn a_change_the_server_never_got_is_reported_and_not_shown() {
    let service = FakeKisaService::with(Scenario::Reference);
    let key = some_thread(&service, GENERIC);
    service.set_offline(true);

    let result = get(|done| {
        service.bulk_mutate_threads(
            BulkRequest {
                operation: BulkOperation::Trash,
                threads: vec![key.clone()],
            },
            done,
        );
    });

    assert_eq!(result.failed, std::slice::from_ref(&key));
    assert!(ask(|done| service.trash_thread(key.clone(), done)).is_err());
    assert!(is_in(&service, &key, Mailbox::Inbox));

    service.set_offline(false);
    get(|done| service.trash_thread(key.clone(), done));
    assert!(is_in(&service, &key, Mailbox::Trash));
}
