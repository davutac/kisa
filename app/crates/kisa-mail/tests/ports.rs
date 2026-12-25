//! What every adapter relies on: sign-ins and mail stay out of logs.

use std::collections::BTreeMap;
use std::sync::Arc;

use kisa_contracts::ServerSecurity;
use kisa_mail::ids::{
    AccountId, LabelId, MailboxRole, MessageId, SystemLabel, ThreadId, user_label_id,
    user_label_path,
};
use kisa_mail::session::{
    BodyStructureNode, EnvelopeAddress, FetchedMessage, ImapAuth, ImapConnectRequest,
    MailboxSearch, MessageEnvelope,
};
use kisa_mail::smtp::{SmtpEnvelope, SmtpSendRequest, SmtpServer};
use kisa_mail::store::{MailAddress, MailboxBatch, MessageBodies, MessageHeader, MessageMetadata};
use secrecy::SecretString;

const PRIVATE: &str = "PRIVATE";

fn private() -> String {
    PRIVATE.to_owned()
}

fn hides(value: &dyn std::fmt::Debug) {
    let printed = format!("{value:?} {value:#?}");
    assert!(!printed.contains(PRIVATE), "{printed}");
}

fn account() -> AccountId {
    AccountId::new("ann@example.com").expect("an id")
}

fn server() -> SmtpServer {
    SmtpServer {
        host: "mail.example.com".into(),
        port: 465,
        security: ServerSecurity::Tls,
    }
}

#[test]
fn a_sign_in_is_not_printed_in_any_request() {
    let user = || "ann@example.com".to_owned();
    for auth in [
        ImapAuth::Password {
            user: user(),
            password: SecretString::from(PRIVATE),
        },
        ImapAuth::OAuth {
            user: user(),
            access_token: SecretString::from(PRIVATE),
            expires_at: 1,
        },
    ] {
        hides(&ImapConnectRequest {
            account_id: account(),
            auth: auth.clone(),
            server: server(),
        });
        hides(&SmtpSendRequest {
            account_id: account(),
            auth,
            envelope: SmtpEnvelope {
                from: private(),
                to: vec![private()],
            },
            message: Arc::from(PRIVATE.as_bytes()),
            permit: Arc::new(|| Box::pin(async { true })),
            server: server(),
        });
    }
}

#[test]
fn mail_is_not_printed_between_the_server_and_the_cache() {
    hides(&FetchedMessage {
        envelope: Some(MessageEnvelope {
            from: vec![EnvelopeAddress {
                address: Some(private()),
                name: Some(private()),
            }],
            subject: Some(private()),
            ..MessageEnvelope::default()
        }),
        headers: Some(PRIVATE.into()),
        sections: Some(BTreeMap::from([("1".into(), PRIVATE.into())])),
        structure: Some(BodyStructureNode {
            parameters: BTreeMap::from([("name".into(), private())]),
            ..BodyStructureNode::default()
        }),
        ..FetchedMessage::default()
    });
    hides(&BodyStructureNode {
        disposition_parameters: BTreeMap::from([("filename".into(), private())]),
        ..BodyStructureNode::default()
    });
    hides(&MailboxSearch::Text { text: private() });
    hides(&MailboxSearch::GmailRaw { query: private() });

    let message_id = MessageId::new("m").expect("an id");
    hides(&MailboxBatch {
        locations: vec![],
        messages: vec![MessageMetadata {
            bcc: vec![private()],
            cc: vec![private()],
            first_reference: None,
            from: MailAddress {
                address: private(),
                name: Some(private()),
            },
            in_reply_to: None,
            message_id: message_id.clone(),
            otp_headers: Some(vec![MessageHeader {
                name: "otp-token".into(),
                value: private(),
            }]),
            received_at: 1,
            reply_to: Some(private()),
            rfc822_message_id: None,
            sent_at: None,
            size: 1,
            subject: private(),
            thread_id: ThreadId::new("t").expect("an id"),
            to: vec![private()],
        }],
        path: "INBOX".into(),
        progress: Default::default(),
        uid_validity: 1,
    });
    hides(&MessageHeader {
        name: "otp-token".into(),
        value: private(),
    });
    hides(&MessageBodies {
        failed: false,
        headers: vec![],
        headers_truncated: false,
        html: Some(private()),
        message_id,
        structure: None,
        text: Some(private()),
    });
}

#[test]
fn a_folder_named_like_a_system_label_stays_a_user_label() {
    let folder = user_label_id("TRASH");

    assert_ne!(folder, LabelId::from(SystemLabel::Trash));
    assert_eq!(SystemLabel::parse(folder.as_str()), None);
    assert_eq!(user_label_path(folder.as_str()), Some("TRASH"));
    assert_eq!(user_label_path("TRASH"), None);
}

#[test]
fn a_mailbox_is_what_the_server_marks_it_and_the_inbox_by_name() {
    assert_eq!(MailboxRole::of("inbox", None), MailboxRole::Inbox);
    assert_eq!(
        MailboxRole::of("Inbox", Some("\\Trash")),
        MailboxRole::Inbox
    );
    assert_eq!(
        MailboxRole::of("Papierkorb", Some("\\Trash")),
        MailboxRole::Trash
    );
    assert_eq!(MailboxRole::of("Trash", None), MailboxRole::None);
    for unknown in ["Trash", "\\None", "\\HasNoChildren", ""] {
        assert_eq!(MailboxRole::of("Folder", Some(unknown)), MailboxRole::None);
    }
}
