//! How much of a conversation a model is shown.

use kisa_contracts::{EpochMs, Reply, ThreadKey};
use kisa_text::{utf16, whitespace};
use serde::Serialize;

use crate::host::{AiHost, CachedConversation};

const MAX_MESSAGES: usize = 50;
const MAX_CHARACTERS: usize = 60_000;
const MAX_MESSAGE_CHARACTERS: usize = 12_000;

/// The latest messages of a conversation, oldest first. Written into prompts as JSON, never
/// printed: neither type has `Debug`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ThreadContext {
    pub messages: Vec<ContextMessage>,
    pub omitted_earlier_messages: bool,
    pub subject: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ContextMessage {
    body: String,
    from: String,
    sent_at: EpochMs,
    subject: String,
    to: Vec<String>,
}

/// Reads the cache only.
pub(crate) async fn load_context(host: &dyn AiHost, key: &ThreadKey) -> Reply<ThreadContext> {
    let conversation = host
        .cached_conversation(key, MAX_MESSAGES)
        .await
        .map_err(|_| "Could not load the email conversation for AI")?;

    conversation
        .filter(|conversation| !conversation.messages.is_empty())
        .map(bounded)
        .ok_or_else(|| "This email conversation is not available in the local cache".into())
}

fn bounded(conversation: CachedConversation) -> ThreadContext {
    let lengths = || {
        conversation
            .messages
            .iter()
            .map(|message| utf16::len(message.body.as_deref().unwrap_or_default()))
    };
    let omitted_earlier_messages = conversation.message_count > conversation.messages.len()
        || lengths().any(|length| length > MAX_MESSAGE_CHARACTERS)
        || lengths().sum::<usize>() > MAX_CHARACTERS;

    let mut messages = Vec::new();
    let mut remaining = MAX_CHARACTERS;

    for message in conversation.messages.into_iter().take(MAX_MESSAGES) {
        if remaining == 0 {
            break;
        }
        let body = message.body.unwrap_or_default();
        let body = utf16::prefix(&body, remaining.min(MAX_MESSAGE_CHARACTERS));
        let body = whitespace::trim(body).to_owned();
        remaining -= utf16::len(&body);
        messages.push(ContextMessage {
            body,
            from: message.from,
            sent_at: message.received_at,
            subject: message.subject,
            to: message.to,
        });
    }
    messages.reverse();

    ThreadContext {
        messages,
        omitted_earlier_messages,
        subject: conversation.subject,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::CachedMessage;

    fn conversation(bodies: impl IntoIterator<Item = String>) -> CachedConversation {
        let messages: Vec<CachedMessage> = bodies
            .into_iter()
            .map(|body| CachedMessage {
                body: Some(body),
                from: "a@example.com".into(),
                received_at: 0,
                subject: "Subject".into(),
                to: Vec::new(),
            })
            .collect();
        CachedConversation {
            subject: "Subject".into(),
            message_count: messages.len(),
            messages,
        }
    }

    fn lengths(context: &ThreadContext) -> Vec<usize> {
        context
            .messages
            .iter()
            .map(|message| message.body.len())
            .collect()
    }

    /// These limits are what the user is told leaves the computer.
    #[test]
    fn no_more_mail_is_shown_than_promised() {
        let context = bounded(conversation(["x".repeat(12_001)]));
        assert_eq!(lengths(&context), [12_000]);
        assert!(context.omitted_earlier_messages);

        let context = bounded(conversation((0..8).map(|_| "x".repeat(11_000))));
        assert_eq!(
            lengths(&context),
            [5_000, 11_000, 11_000, 11_000, 11_000, 11_000]
        );
        assert!(context.omitted_earlier_messages);

        let context = bounded(conversation((0..60).map(|_| "x".into())));
        assert_eq!(context.messages.len(), 50);
    }

    #[test]
    fn a_conversation_shown_whole_says_so() {
        let context = bounded(conversation(["newest".into(), "oldest".into()]));

        assert!(!context.omitted_earlier_messages);
        assert_eq!(context.messages[0].body, "oldest");
    }
}
