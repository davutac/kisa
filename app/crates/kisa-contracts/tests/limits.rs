//! What a service refuses before it starts. These bound the work one request can cause and keep
//! malformed mail from being stored, scheduled or sent.

use kisa_contracts::{
    AccountId, ContentId, DraftId, DraftInput, DraftKind, HtmlAndText, MAX_SUBJECT_LENGTH,
    ScheduleRequest, ScheduledEditAction, ScheduledKey, ThreadId,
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
fn a_message_with_a_blank_recipient_in_any_field_is_refused() {
    assert!(draft().validate().is_ok());

    let blank = vec!["friend@example.com".to_owned(), String::new()];
    for field in ["to", "cc", "bcc"] {
        let mut draft = draft();
        match field {
            "to" => draft.to.clone_from(&blank),
            "cc" => draft.cc.clone_from(&blank),
            _ => draft.bcc.clone_from(&blank),
        }
        assert!(draft.validate().is_err(), "{field}");
    }
}

/// Sending is what refuses a subject that is too long.
#[test]
fn a_draft_is_saved_whatever_the_length_of_its_subject() {
    let mut draft = draft();
    draft.subject = "x".repeat(MAX_SUBJECT_LENGTH + 1);

    assert!(draft.validate().is_ok());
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
        key: ScheduledKey {
            account_id: account(1),
            draft_id: DraftId::new("d").expect("an id"),
        },
        draft: bad,
        scheduled_at: 1,
    };
    assert!(request.validate().is_err());
}
