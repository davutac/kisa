//! The words of notifications. Senders wrote most of them, so they are cleaned and cut short.

use std::borrow::Cow;
use std::sync::Arc;

use kisa_contracts::{
    NotificationChoice, NotificationTarget, OsNotification, OutcomeKind, ScheduledKey, ThreadKey,
};
use kisa_store::reads::NotificationMessage;

const MAX_BODY_BYTES: usize = 128;
const MAX_HEADING_BYTES: usize = 64;
const ELLIPSIS: &str = "…";

/// Whether the system reads a notification's body as markup, as Linux desktops do.
const BODY_IS_MARKUP: bool = cfg!(target_os = "linux");

pub fn new_mail(message: &NotificationMessage, icon: Option<Arc<[u8]>>) -> OsNotification {
    let key = ThreadKey {
        account_id: message.account_id.clone(),
        thread_id: message.thread_id.clone(),
    };
    let copy = new_mail_copy(message, BODY_IS_MARKUP);

    OsNotification {
        id: format!("{}:{}", message.account_id, message.message_id),
        group: Some(message.account_id.clone()),
        title: copy.title,
        subtitle: copy.subtitle,
        body: copy.body,
        icon,
        buttons: vec![
            NotificationChoice::Open,
            NotificationChoice::MarkAsRead,
            NotificationChoice::Trash,
        ],
        silent: false,
        target: Some(if message.has_one_time_code {
            NotificationTarget::OneTimeCode(key)
        } else {
            NotificationTarget::Thread(key)
        }),
    }
}

struct Copy {
    title: String,
    subtitle: Option<String>,
    body: String,
}

fn new_mail_copy(message: &NotificationMessage, body_is_markup: bool) -> Copy {
    if message.has_one_time_code {
        return Copy {
            title: shorten(
                &format!("One-time code from {}", message.from_address),
                MAX_HEADING_BYTES,
            ),
            subtitle: None,
            body: "Click to copy the latest code and mark as read.".to_owned(),
        };
    }

    let name = clean(message.from_name.as_deref().unwrap_or_default());
    let address = clean(&message.from_address);
    let sender = if name.is_empty() || name == address {
        address
    } else {
        format!("{name} <{address}>")
    };
    let subject = match clean(&message.subject) {
        subject if subject.is_empty() => "(No subject)".to_owned(),
        subject => subject,
    };
    let body = shorten(&message.snippet, MAX_BODY_BYTES);

    Copy {
        title: shorten(&sender, MAX_HEADING_BYTES),
        subtitle: Some(shorten(&subject, MAX_HEADING_BYTES)),
        // After it was cut, so that no escape is.
        body: if body_is_markup { escape(&body) } else { body },
    }
}

pub fn copy_failed() -> OsNotification {
    OsNotification {
        id: "one-time-code-failed".to_owned(),
        group: None,
        title: "Could not copy one-time code".to_owned(),
        subtitle: None,
        body: "Open Kisa to check the latest message.".to_owned(),
        icon: None,
        buttons: Vec::new(),
        silent: true,
        target: None,
    }
}

pub fn scheduled(key: &ScheduledKey, kind: OutcomeKind) -> OsNotification {
    let (title, body) = match kind {
        OutcomeKind::Sent => ("Scheduled email sent", "A scheduled email was sent."),
        OutcomeKind::Attention => ("Scheduled email needs attention", "Open Kisa to review it."),
    };

    OsNotification {
        id: format!("scheduled:{}:{}", key.account_id, key.draft_id),
        group: None,
        title: title.to_owned(),
        subtitle: None,
        body: body.to_owned(),
        icon: None,
        buttons: Vec::new(),
        silent: false,
        target: Some(NotificationTarget::Scheduled {
            key: key.clone(),
            kind,
        }),
    }
}

/// One line without control characters, or those that make text run the other way and could make
/// one sender look like another.
fn clean(text: &str) -> String {
    let is_unsafe = |character: char| {
        character.is_control()
            || matches!(character, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
    };

    text.split(|character: char| character.is_whitespace() || is_unsafe(character))
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn shorten(text: &str, max_bytes: usize) -> String {
    let clean = clean(text);

    if clean.len() <= max_bytes {
        return clean;
    }

    let end = clean.floor_char_boundary(max_bytes - ELLIPSIS.len());

    format!("{}{ELLIPSIS}", clean[..end].trim_end())
}

fn escape(text: &str) -> String {
    let text = Cow::Borrowed(text);

    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use kisa_contracts::{AccountId, MessageId, ThreadId};

    use super::*;

    fn message() -> NotificationMessage {
        NotificationMessage {
            account_id: AccountId::new("user@example.com").expect("a valid id"),
            from_address: "sender@example.com".to_owned(),
            from_name: Some("Sender".to_owned()),
            has_one_time_code: false,
            message_id: MessageId::new("new").expect("a valid id"),
            needs_body: false,
            snippet: "A short preview".to_owned(),
            subject: "A subject".to_owned(),
            thread_id: ThreadId::new("thread").expect("a valid id"),
        }
    }

    #[test]
    fn a_senders_text_is_cleaned_and_cut_short() {
        let copy = new_mail_copy(
            &NotificationMessage {
                from_name: Some(format!("Trusted\0\u{202e}evil{}", "🙂".repeat(40))),
                snippet: "word ".repeat(100),
                subject: "\r\n\t".to_owned(),
                ..message()
            },
            false,
        );

        assert!(copy.title.starts_with("Trusted evil🙂"));
        assert!(copy.title.len() <= MAX_HEADING_BYTES);
        assert!(copy.body.ends_with("word…"));
        assert!(copy.body.len() <= MAX_BODY_BYTES);
        assert_eq!(copy.subtitle.as_deref(), Some("(No subject)"));
    }

    #[test]
    fn a_body_stays_text_where_the_system_reads_markup() {
        let message = NotificationMessage {
            snippet: "Mara <mara@example.com> wrote: a & b".to_owned(),
            ..message()
        };

        assert_eq!(
            new_mail_copy(&message, true).body,
            "Mara &lt;mara@example.com&gt; wrote: a &amp; b"
        );
        assert_eq!(new_mail_copy(&message, false).body, message.snippet);
    }

    #[test]
    fn a_one_time_code_is_never_shown() {
        let shown = new_mail(
            &NotificationMessage {
                has_one_time_code: true,
                snippet: "Your code is 042817".to_owned(),
                subject: "Your code is 042817".to_owned(),
                ..message()
            },
            None,
        );

        assert_eq!(shown.title, "One-time code from sender@example.com");
        assert_eq!(
            shown.body,
            "Click to copy the latest code and mark as read."
        );
        assert_eq!(shown.subtitle, None);
        assert!(matches!(
            shown.target,
            Some(NotificationTarget::OneTimeCode(_))
        ));
    }
}
