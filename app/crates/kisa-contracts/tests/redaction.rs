//! Printing a value for a log or a failed assertion must not print mail.

use std::fmt::Debug;
use std::path::PathBuf;
use std::sync::Arc;

use kisa_contracts::{
    AccountId, AiAnswer, AiCleanupRequest, AiEmailRequest, AiQuestion, AiQuestionId,
    AiQuestionStep, AiReplyRequest, AiSearch, AiWrittenDraft, AiWrittenReply, AttachmentCapability,
    AttachmentPreview, AttachmentSummary, Draft, DraftAttachment, DraftChange, DraftId, DraftInput,
    DraftKind, EmailSignature, FreeformSignature, HtmlAndText, KisaEvent, LearnStylesRequest,
    MailThread, MessageBody, MessageId, NewMessage, OsNotification, PreviewKind, ReferenceId,
    ReplyAction, SearchField, SearchFilter, SearchRequest, SignatureSnapshot, StructuredSignature,
    StyleExample, StyleExampleId, StyleLesson, StyleLessonId, Template, TemplateChange, TemplateId,
    TemplateInput, ThreadId, ThreadKey, ThreadListChange, ThreadMessage, ThreadReply,
    ThreadSummary, UserFile, WindowId, WritingStyle, WritingStyleId,
};

const PRIVATE: &str = "PRIVATE";

fn private() -> String {
    PRIVATE.to_owned()
}

fn hides(value: &dyn Debug) {
    let printed = format!("{value:?} {value:#?}");
    assert!(!printed.contains(PRIVATE), "{printed}");
}

fn body() -> HtmlAndText {
    HtmlAndText {
        html: private(),
        text: private(),
    }
}

fn account() -> AccountId {
    AccountId::new("ann@example.com").expect("an id")
}

fn attachment() -> AttachmentSummary {
    AttachmentSummary {
        attachment_id: None,
        filename: private(),
        media_type: "text/plain".into(),
        message_id: MessageId::new("m").expect("an id"),
        part_id: None,
        size: 1,
    }
}

fn thread_id() -> ThreadId {
    ThreadId::new("t").expect("an id")
}

fn snapshot() -> SignatureSnapshot {
    SignatureSnapshot {
        account_id: account(),
        html: private(),
        image_asset_id: None,
        image_content_id: None,
        text: private(),
    }
}

#[test]
fn received_mail_is_not_printed() {
    let summary = ThreadSummary {
        account_id: account(),
        attachments: vec![attachment()],
        from: private(),
        has_attachments: true,
        has_one_time_code: true,
        is_unread: true,
        labels: vec![],
        latest_at: 1,
        message_count: 1,
        places: vec![],
        snippet: private(),
        subject: private(),
        thread_id: thread_id(),
    };
    hides(&KisaEvent::ThreadListUpdated {
        changes: vec![ThreadListChange::Upsert(summary)],
    });

    let message = ThreadMessage {
        attachments: vec![attachment()],
        bcc: Some(private()),
        body: MessageBody {
            html: Some(private()),
            text: Some(private()),
        },
        cc: Some(private()),
        from: private(),
        id: MessageId::new("m").expect("an id"),
        label_ids: vec![],
        reply_to: Some(private()),
        sender_authenticated: true,
        sender_brand: None,
        sent_at: 1,
        snippet: private(),
        subject: private(),
        to: Some(private()),
    };
    hides(&message.body);
    hides(&message.attachments);
    hides(&MailThread {
        account_id: account(),
        awaits_server: false,
        labels: vec![],
        messages: vec![message],
        places: vec![],
        subject: private(),
        thread_id: thread_id(),
    });
    hides(&AttachmentPreview {
        bytes: Arc::from(PRIVATE.as_bytes()),
        filename: private(),
        kind: PreviewKind::Pdf,
        media_type: "application/pdf".into(),
    });
    hides(&OsNotification {
        id: "ann@example.com:m".into(),
        group: Some(account()),
        title: private(),
        subtitle: Some(private()),
        body: private(),
        icon: None,
        buttons: vec![],
        silent: false,
        target: None,
    });
}

#[test]
fn written_mail_is_not_printed() {
    let input = DraftInput {
        account_id: Some(account()),
        attachments: vec![DraftAttachment {
            content_id: None,
            filename: private(),
            id: "a".into(),
            media_type: "text/plain".into(),
            reference_id: ReferenceId::new("r").expect("an id"),
            size: 1,
        }],
        bcc: vec![private()],
        body: body(),
        cc: vec![private()],
        id: DraftId::new("d").expect("an id"),
        kind: DraftKind::New,
        message_id: None,
        signature: Some(snapshot()),
        signature_removed: false,
        subject: private(),
        thread_id: None,
        to: vec![private()],
    };
    hides(&input.attachments);
    hides(&KisaEvent::DraftChanged {
        to: WindowId(1),
        change: DraftChange::Upsert(Draft {
            input,
            created_at: 1,
            updated_at: 1,
        }),
    });

    let capability = AttachmentCapability::new(PRIVATE).expect("a capability");
    hides(&capability);
    hides(&NewMessage {
        account_id: account(),
        attachments: vec![capability.clone()],
        bcc: vec![private()],
        body: body(),
        cc: vec![private()],
        draft_id: None,
        signature: Some(snapshot()),
        subject: private(),
        to: vec![private()],
    });
    hides(&ThreadReply {
        account_id: account(),
        action: ReplyAction::Reply,
        attachments: vec![capability],
        bcc: vec![private()],
        body: body(),
        cc: vec![private()],
        draft_id: None,
        message_id: MessageId::new("m").expect("an id"),
        signature: Some(snapshot()),
        thread_id: thread_id(),
        to: vec![private()],
    });
    hides(&KisaEvent::TemplateChanged(TemplateChange::Upsert(
        Template {
            input: TemplateInput {
                account_id: None,
                bcc: vec![private()],
                body: body(),
                cc: vec![private()],
                id: TemplateId::new("t").expect("an id"),
                name: private(),
                subject: private(),
                to: vec![private()],
            },
            created_at: 1,
            updated_at: 1,
        },
    )));
    hides(&snapshot());
    hides(&EmailSignature::Freeform(FreeformSignature {
        html: private(),
        include_on_replies: true,
        text: private(),
    }));
    hides(&EmailSignature::Structured(StructuredSignature {
        name: private(),
        note: private(),
        ..StructuredSignature::default()
    }));
}

#[test]
fn searches_prompts_and_paths_are_not_printed() {
    hides(&SearchRequest {
        account_ids: vec![account()],
        filters: vec![SearchFilter {
            field: SearchField::From,
            value: private(),
        }],
        text: Some(private()),
        ..SearchRequest::default()
    });
    hides(&AiReplyRequest {
        key: ThreadKey {
            account_id: account(),
            thread_id: thread_id(),
        },
        instructions: Some(private()),
        model: None,
        style: None,
    });
    hides(&AiEmailRequest {
        model: None,
        notes: private(),
        subject: private(),
        style: None,
    });
    hides(&AiCleanupRequest {
        body: private(),
        instructions: Some(private()),
        model: None,
        subject: private(),
    });
    hides(&AiSearch {
        filters: vec![SearchFilter {
            field: SearchField::From,
            value: private(),
        }],
        text: private(),
    });
    hides(&AiQuestion {
        account_ids: vec![account()],
        filters: vec![SearchFilter {
            field: SearchField::From,
            value: private(),
        }],
        received_before: None,
        received_from: None,
        id: AiQuestionId(1),
        model: None,
        question: private(),
    });
    hides(&AiQuestionStep::Reading { from: private() });
    hides(&LearnStylesRequest {
        id: StyleLessonId(1),
        account_ids: vec![account()],
        lesson: StyleLesson::Described(private()),
        model: None,
    });
    hides(&WritingStyle {
        id: WritingStyleId::new("style").expect("an id"),
        name: private(),
        instructions: private(),
        examples: vec![StyleExample {
            id: StyleExampleId(1),
            account_id: account(),
            text: private(),
        }],
        is_generic: false,
    });
    hides(&AiAnswer::Text {
        sources: Vec::new(),
        text: private(),
    });
    hides(&AiAnswer::List(AiSearch {
        filters: Vec::new(),
        text: private(),
    }));
    hides(&AiWrittenReply {
        body: private(),
        style: None,
    });
    hides(&AiWrittenDraft {
        body: private(),
        style: None,
        subject: private(),
    });
    hides(
        &UserFile::from_a_file_the_user_picked_dropped_or_pasted(
            PathBuf::from("/home/ann/PRIVATE.pdf"),
            "application/pdf",
        )
        .expect("a file"),
    );
}
