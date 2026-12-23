//! A message leaves once, or not at all, and its draft lives until it has.

mod support;

use std::time::Duration;

use kisa_contracts::{
    AttachmentRequest, CancelOutcome, DraftId, KisaService, Mailbox, PrepareAttachment, SendResult,
    ThreadLoadRequest, UserFile, WindowId, fallback,
};
use kisa_fake::{FakeKisaService, Method, Scenario};
use support::*;

const ADDRESS: &str = "maya@fernhill.example";
const SUBJECT: &str = "Plan";

fn service() -> FakeKisaService {
    FakeKisaService::with(Scenario::Reference)
}

fn undo(service: &FakeKisaService, window: WindowId, id: &DraftId) -> CancelOutcome {
    get(|done| service.cancel_send(window, account(ADDRESS), id.clone(), done))
}

fn seconds(count: u64) -> Duration {
    Duration::from_secs(count)
}

#[test]
fn a_message_waits_out_the_undo_delay_and_leaves_once() {
    let service = service();
    let draft = draft(ADDRESS, "draft", SUBJECT);
    let sent = send(&service, &draft);

    service.advance(seconds(9));
    assert!(sent.is_waiting());
    assert_eq!(sent_with(&service, ADDRESS, SUBJECT), 0);

    service.advance(seconds(1));
    assert!(matches!(sent.reply(), Ok(SendResult::Sent { .. })));
    assert_eq!(undo(&service, WINDOW, &draft.id), CancelOutcome::TooLate);

    service.advance(seconds(60));
    assert_eq!(sent_with(&service, ADDRESS, SUBJECT), 1);
    assert!(stash(&service, ADDRESS).is_empty());
}

#[test]
fn undo_keeps_the_draft_and_its_next_send_gets_a_full_delay() {
    let service = service();
    let draft = draft(ADDRESS, "draft", SUBJECT);
    let first = send(&service, &draft);
    service.advance(seconds(6));

    assert_eq!(undo(&service, WINDOW, &draft.id), CancelOutcome::Canceled);
    assert_eq!(first.reply(), Ok(SendResult::Canceled));
    assert_eq!(stash(&service, ADDRESS), std::slice::from_ref(&draft.id));

    let second = send(&service, &draft);
    // The first send would have left by now.
    service.advance(seconds(6));
    assert!(second.is_waiting());
    assert_eq!(undo(&service, WINDOW, &draft.id), CancelOutcome::Canceled);

    service.advance(seconds(60));
    assert_eq!(sent_with(&service, ADDRESS, SUBJECT), 0);
}

#[test]
fn a_second_send_of_a_waiting_message_is_refused() {
    let service = service();
    let draft = draft(ADDRESS, "draft", SUBJECT);
    let first = send(&service, &draft);

    assert!(submit(&service, &draft, Vec::new()).reply().is_err());

    service.advance(seconds(60));
    assert!(first.reply().is_ok());
    assert_eq!(sent_with(&service, ADDRESS, SUBJECT), 1);
}

#[test]
fn a_message_that_could_not_leave_stays_a_draft() {
    let service = service();
    let draft = draft(ADDRESS, "draft", SUBJECT);
    service.fail_next(Method::SendMessage, "The mail server refused the message");
    let sent = send(&service, &draft);
    service.advance(seconds(10));

    assert!(sent.reply().is_err());
    assert_eq!(sent_with(&service, ADDRESS, SUBJECT), 0);
    assert_eq!(stash(&service, ADDRESS), [draft.id]);
}

#[test]
fn closing_the_window_does_not_stop_a_sent_message() {
    let service = service();
    let sent = send(&service, &draft(ADDRESS, "draft", SUBJECT));
    service.window_closed(WINDOW);
    service.advance(seconds(10));

    assert!(sent.reply().is_ok());
    assert_eq!(sent_with(&service, ADDRESS, SUBJECT), 1);
}

#[test]
fn a_disconnected_account_sends_nothing_more() {
    let service = service();
    let sent = send(&service, &draft(ADDRESS, "draft", SUBJECT));
    get(|done| service.disconnect_account(account(ADDRESS), done));
    service.advance(seconds(60));

    assert!(sent.reply().is_err());
}

#[test]
fn an_attached_file_arrives_whole_and_only_for_the_window_that_picked_it() {
    let service = service();
    let directory = tempfile::tempdir().expect("a directory");
    let path = directory.path().join("plan.pdf");
    std::fs::write(&path, b"%PDF-1.4 every byte").expect("a written file");
    let file = UserFile::from_a_file_the_user_picked_dropped_or_pasted(path, "application/pdf")
        .expect("a file");
    let picked = get(|done| service.authorize_outgoing_attachments(WINDOW, vec![file], done));
    let wanted = vec![PrepareAttachment {
        reference_id: picked[0].reference_id.clone(),
        content_id: None,
    }];

    assert!(
        ask(|done| service.prepare_outgoing_attachments(WindowId(2), wanted.clone(), done))
            .is_err()
    );

    let capabilities = get(|done| service.prepare_outgoing_attachments(WINDOW, wanted, done));
    let mut message = draft(ADDRESS, "draft", SUBJECT);
    message.attachments = picked;
    get(|done| service.save_draft(WINDOW, message.clone(), done));
    let sent = submit(&service, &message, capabilities);
    service.advance(seconds(10));
    assert!(sent.reply().is_ok());

    let summary = listed(&service, ADDRESS, Mailbox::Sent)
        .into_iter()
        .find(|thread| thread.subject == SUBJECT)
        .expect("the sent message");
    let request = ThreadLoadRequest {
        key: summary.key(),
        cached_only: false,
    };
    let thread = get(|done| service.load_thread(request, done));
    let attachment = &thread.messages[0].attachments[0];
    let preview = service.attachment_preview(AttachmentRequest {
        account_id: account(ADDRESS),
        attachment_id: attachment.attachment_id.clone().expect("an id"),
        message_id: attachment.message_id.clone(),
        part_id: attachment.part_id.clone(),
    });
    let loaded = get(|done| preview.load(done));

    assert_eq!(&*loaded.bytes, b"%PDF-1.4 every byte");
    assert_eq!(loaded.filename, "plan.pdf");
}

#[test]
fn a_closed_window_can_send_nothing() {
    let service = service();
    let draft = draft(ADDRESS, "draft", SUBJECT);
    service.window_closed(WINDOW);

    assert_eq!(
        submit(&service, &draft, Vec::new())
            .reply()
            .map_err(|error| error.message().to_owned()),
        Err(fallback::WINDOW_UNKNOWN.to_owned())
    );
}
