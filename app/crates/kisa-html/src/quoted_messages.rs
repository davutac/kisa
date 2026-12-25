//! The earlier messages a message quotes at its end, set apart from what the
//! message itself says so the conversation can offer each one by itself, and
//! matched to the messages the conversation already shows.

use crate::address::parse_mailbox;
use crate::js_text::trim;
use crate::quoted_html::split_quoted_html;
use crate::quoted_text::sender::QuoteSender;
use crate::quoted_text::split_quoted_text_chain;

/// A message body as it is shown: its HTML, or its text when it has none.
#[derive(Clone, PartialEq, Eq)]
pub enum BodyContent {
    Html(String),
    Text(String),
}

impl std::fmt::Debug for BodyContent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Html(_) => "Html(..)",
            Self::Text(_) => "Text(..)",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuotedMessage {
    pub body: BodyContent,
    pub sender: QuoteSender,
}

#[derive(Clone, PartialEq, Eq)]
pub struct SplitMessageBody {
    /// The message without the quotes at its end.
    pub reply: BodyContent,
    /// Each earlier message it quotes, nearest first.
    pub quotes: Vec<QuotedMessage>,
    /// The whole message as text, quotes included, for copying.
    pub copy_text: String,
}

impl std::fmt::Debug for SplitMessageBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SplitMessageBody")
            .field("quotes", &self.quotes)
            .finish_non_exhaustive()
    }
}

/// A body and the chain of messages quoted at its end, or nothing without one.
/// Reads the whole message, so it belongs off the thread that draws.
#[must_use]
pub fn split_quoted_messages(html: Option<&str>, text: Option<&str>) -> Option<SplitMessageBody> {
    if let Some(html) = html {
        let split = split_quoted_html(html)?;

        return Some(SplitMessageBody {
            reply: BodyContent::Html(split.html),
            quotes: split
                .quotes
                .into_iter()
                .map(|quote| QuotedMessage {
                    body: BodyContent::Html(quote.html),
                    sender: quote.sender,
                })
                .collect(),
            copy_text: text.map_or(split.text, str::to_owned),
        });
    }

    let text = text?;
    let chain = split_quoted_text_chain(text)?;

    Some(SplitMessageBody {
        reply: BodyContent::Text(chain.reply),
        quotes: chain
            .quotes
            .into_iter()
            .map(|quote| QuotedMessage {
                body: BodyContent::Text(quote.text),
                sender: quote.sender,
            })
            .collect(),
        copy_text: text.to_owned(),
    })
}

/// Whether a body may hold words of someone else: a quote or a forwarded message, at its end or
/// anywhere else. For where they must not get to. [`split_quoted_messages`] is for showing a message,
/// so it sets apart only what it is sure of; this says yes to all that looks like a quote.
#[must_use]
pub fn quotes_someone(body: &BodyContent) -> bool {
    match body {
        BodyContent::Html(html) => crate::quoted_html::has_signs_of_quote(html),
        BodyContent::Text(text) => crate::quoted_text::has_signs_of_quote(text),
    }
}

fn is_same_text(left: Option<&str>, right: Option<&str>) -> bool {
    left.zip(right)
        .is_some_and(|(left, right)| trim(left).to_lowercase() == trim(right).to_lowercase())
}

fn is_from(from: &str, sender: &QuoteSender) -> bool {
    let from = parse_mailbox(from);

    match &sender.email {
        Some(email) => is_same_text(Some(from.email), Some(email)),
        None => is_same_text(from.name, sender.name.as_deref()),
    }
}

/// The conversation's own message each quote most likely repeats, as an index
/// into the `From` headers of the messages before this one, oldest first. None
/// for a quote of mail the conversation does not hold. A reply quotes the
/// message before it, which quotes the one before that, so each quote is
/// looked for among the messages older than the last one found.
#[must_use]
pub fn match_quoted_messages<'a>(
    senders: impl IntoIterator<Item = &'a QuoteSender>,
    earlier_from: &[&str],
) -> Vec<Option<usize>> {
    let mut end = earlier_from.len();

    senders
        .into_iter()
        .map(|sender| {
            let index = earlier_from[..end]
                .iter()
                .rposition(|from| is_from(from, sender))?;

            end = index;

            Some(index)
        })
        .collect()
}
