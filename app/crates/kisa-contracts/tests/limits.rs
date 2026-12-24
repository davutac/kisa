//! What a service refuses before it starts. These bound the work one request can cause and keep
//! malformed mail from being stored, scheduled or sent.

use std::num::NonZeroU32;

use kisa_contracts::{
    AccountId, AttachmentCapability, BulkOperation, BulkRequest, ContentId, DeliveryState,
    DraftAttachment, DraftId, DraftInput, DraftKind, HtmlAndText, MAX_BULK_THREADS,
    MAX_OUTGOING_ATTACHMENT_COUNT, MAX_SCHEDULED_PREVIEW_LENGTH, MAX_SCHEDULED_SCOPE_ACCOUNTS,
    MAX_SIGNATURE_HTML_LENGTH, MAX_SUBJECT_LENGTH, MessageId, NewMessage, ReferenceId, ReplyAction,
    SCHEDULED_PAGE_SIZE, ScheduleRequest, ScheduledEditAction, ScheduledKey, ScheduledPage,
    ScheduledPageRequest, ScheduledSummary, SignatureSnapshot, ThreadId, ThreadKey, ThreadReply,
};

fn account(index: usize) -> AccountId {
    AccountId::new(format!("person-{index}@example.com")).expect("an address")
}

fn draft() -> DraftInput {
    DraftInput {
        account_id: Some(account(1)),
        attachments: vec![],
        bcc: vec![],
        body: HtmlAndText {
            html: "<p>Hello</p>".into(),
            text: "Hello".into(),
        },
        cc: vec![],
        id: DraftId::new("draft-1").expect("an id"),
        kind: DraftKind::New,
        message_id: None,
        signature: None,
        signature_removed: false,
        subject: "Hello".into(),
        thread_id: None,
        to: vec!["friend@example.com".into()],
    }
}

fn message() -> NewMessage {
    NewMessage {
        account_id: account(1),
        attachments: vec![],
        bcc: vec![],
        body: HtmlAndText::default(),
        cc: vec![],
        draft_id: None,
        signature: None,
        subject: "Hello".into(),
        to: vec!["friend@example.com".into()],
    }
}

fn reply() -> ThreadReply {
    ThreadReply {
        account_id: account(1),
        action: ReplyAction::ReplyAll,
        attachments: vec![],
        bcc: vec![],
        body: HtmlAndText::default(),
        cc: vec![],
        draft_id: None,
        message_id: MessageId::new("message-1").expect("an id"),
        signature: None,
        thread_id: ThreadId::new("thread-1").expect("an id"),
        to: vec!["friend@example.com".into()],
    }
}

fn attachment() -> DraftAttachment {
    DraftAttachment {
        content_id: None,
        filename: "image.png".into(),
        id: "attachment-1".into(),
        media_type: "image/png".into(),
        reference_id: ReferenceId::new("reference-1").expect("an id"),
        size: 1,
    }
}

fn snapshot(html: String) -> SignatureSnapshot {
    SignatureSnapshot {
        account_id: account(1),
        html,
        image_asset_id: None,
        image_content_id: None,
        text: String::new(),
    }
}

fn scheduled() -> ScheduledSummary {
    ScheduledSummary {
        key: ScheduledKey {
            account_id: account(1),
            draft_id: DraftId::new("d").expect("an id"),
        },
        attachments: vec![],
        attention_reason: None,
        delivery_state: DeliveryState::Scheduled,
        next_attempt_at: None,
        preview: "x".repeat(MAX_SCHEDULED_PREVIEW_LENGTH),
        recipients: vec!["friend@example.com".into()],
        revision: NonZeroU32::MIN,
        scheduled_at: 1,
        subject: "Hello".into(),
    }
}

#[test]
fn an_id_is_never_empty() {
    assert!(AccountId::new("").is_err());
    assert!(ThreadId::try_from(String::new()).is_err());
    assert!(serde_json::from_str::<DraftId>("\"\"").is_err());
    assert_eq!(
        serde_json::from_str::<DraftId>("\"d\"").expect("an id"),
        "d"
    );
}

#[test]
fn an_inline_image_id_cannot_leave_its_header() {
    assert!(ContentId::new("asset-1@signature.kisa.email").is_ok());
    for id in [
        "",
        "image",
        "@example.com",
        "a@",
        "a@b@c",
        "a b@c",
        "a@b>\r\nX: y",
        "a@b_c",
        "é@b",
    ] {
        assert!(ContentId::new(id).is_err(), "{id:?}");
    }
}

#[test]
fn a_bulk_action_names_between_one_and_the_most_threads() {
    let request = |count: usize| BulkRequest {
        operation: BulkOperation::DeleteForever,
        threads: vec![
            ThreadKey {
                account_id: account(1),
                thread_id: ThreadId::new("t").expect("an id")
            };
            count
        ],
    };

    assert!(request(0).validate().is_err());
    assert!(request(1).validate().is_ok());
    assert!(request(MAX_BULK_THREADS).validate().is_ok());
    assert!(request(MAX_BULK_THREADS + 1).validate().is_err());
}

#[test]
fn a_message_with_a_blank_recipient_in_any_field_is_refused() {
    assert!(message().validate().is_ok());
    assert!(reply().validate().is_ok());
    assert!(draft().validate().is_ok());

    let blank = vec!["friend@example.com".to_owned(), String::new()];
    for field in ["to", "cc", "bcc"] {
        let (mut message, mut reply, mut draft) = (message(), reply(), draft());
        for list in match field {
            "to" => [&mut message.to, &mut reply.to, &mut draft.to],
            "cc" => [&mut message.cc, &mut reply.cc, &mut draft.cc],
            _ => [&mut message.bcc, &mut reply.bcc, &mut draft.bcc],
        } {
            list.clone_from(&blank);
        }
        assert!(message.validate().is_err(), "{field}");
        assert!(reply.validate().is_err(), "{field}");
        assert!(draft.validate().is_err(), "{field}");
    }
}

#[test]
fn a_message_carries_a_bounded_number_of_attachments() {
    let capability = AttachmentCapability::new("capability").expect("a capability");
    let mut message = message();
    let mut reply = reply();
    let mut draft = draft();

    message.attachments = vec![capability.clone(); MAX_OUTGOING_ATTACHMENT_COUNT];
    reply.attachments = message.attachments.clone();
    draft.attachments = vec![attachment(); MAX_OUTGOING_ATTACHMENT_COUNT];
    assert!(message.validate().is_ok());
    assert!(reply.validate().is_ok());
    assert!(draft.validate().is_ok());

    message.attachments.push(capability.clone());
    reply.attachments.push(capability);
    draft.attachments.push(attachment());
    assert!(message.validate().is_err());
    assert!(reply.validate().is_err());
    assert!(draft.validate().is_err());
}

#[test]
fn lengths_count_utf16_units() {
    // Two units and four bytes each: at the limit in units, twice over it in bytes.
    let at_limit = "\u{1f600}".repeat(MAX_SUBJECT_LENGTH / 2);

    let mut message = message();
    message.subject = at_limit.clone();
    assert!(message.validate().is_ok());
    message.subject.push('x');
    assert!(message.validate().is_err());

    // A draft is saved whatever its subject; sending is what refuses it.
    let mut draft = draft();
    draft.subject = format!("{at_limit}x");
    assert!(draft.validate().is_ok());

    // One unit and three bytes each.
    let mut item = scheduled();
    item.preview = "€".repeat(MAX_SCHEDULED_PREVIEW_LENGTH);
    assert!(item.validate().is_ok());
    item.preview.push('x');
    assert!(item.validate().is_err());
}

#[test]
fn an_oversized_signature_is_refused_wherever_it_travels() {
    let oversized = Some(snapshot("x".repeat(MAX_SIGNATURE_HTML_LENGTH + 1)));

    let mut message = message();
    message.signature = Some(snapshot("x".repeat(MAX_SIGNATURE_HTML_LENGTH)));
    assert!(message.validate().is_ok());
    message.signature = oversized.clone();
    assert!(message.validate().is_err());

    let mut reply = reply();
    reply.signature = oversized.clone();
    assert!(reply.validate().is_err());

    let mut draft = draft();
    draft.signature = oversized;
    assert!(draft.validate().is_err());
}

#[test]
fn scheduled_mail_is_asked_for_in_bounded_scopes_and_pages() {
    let request = |count: usize| ScheduledPageRequest {
        account_ids: (0..count).map(account).collect(),
        cursor: Some("opaque-cursor".into()),
    };
    assert!(request(MAX_SCHEDULED_SCOPE_ACCOUNTS).validate().is_ok());
    assert!(
        request(MAX_SCHEDULED_SCOPE_ACCOUNTS + 1)
            .validate()
            .is_err()
    );

    let page = |count: usize| ScheduledPage {
        items: vec![scheduled(); count],
        next_cursor: None,
    };
    assert!(page(SCHEDULED_PAGE_SIZE).validate().is_ok());
    assert!(page(SCHEDULED_PAGE_SIZE + 1).validate().is_err());

    let mut item = scheduled();
    item.subject = "x".repeat(MAX_SUBJECT_LENGTH + 1);
    assert!(
        ScheduledPage {
            items: vec![item],
            next_cursor: None
        }
        .validate()
        .is_err()
    );
}

#[test]
fn every_way_to_schedule_checks_the_draft_it_carries() {
    let mut bad = draft();
    bad.to = vec![String::new()];
    let actions = |draft: DraftInput| {
        [
            ScheduledEditAction::Save {
                draft: draft.clone(),
            },
            ScheduledEditAction::Reschedule {
                allow_possible_duplicate: false,
                draft: draft.clone(),
                scheduled_at: 1,
            },
            ScheduledEditAction::SendNow {
                allow_possible_duplicate: false,
                draft,
            },
        ]
    };

    assert!(
        actions(draft())
            .iter()
            .all(|action| action.validate().is_ok())
    );
    assert!(
        actions(bad.clone())
            .iter()
            .all(|action| action.validate().is_err())
    );

    let request = ScheduleRequest {
        key: scheduled().key,
        draft: bad,
        scheduled_at: 1,
    };
    assert!(request.validate().is_err());
}
