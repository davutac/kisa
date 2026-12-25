//! Search over the mail, ranked as the database's full-text index ranks it.
//!
//! The real service asks SQLite FTS5. This computes the same `bm25` score over the few messages
//! here, so that results come in the order the reference app shows them.

use kisa_contracts::{Reply, SearchField, SearchFilter, SearchRequest, SearchResults, ThreadKey};
use kisa_mail::ids::{SystemLabel, USER_LABEL_PREFIX};
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use super::FakeWorld;
use super::mail::{Conversation, Message};

const DEFAULT_LIMIT: u32 = 50;
const MAX_LIMIT: u32 = 200;

/// How much a match counts in the subject, the sender and the body.
const WEIGHTS: [f64; 3] = [10.0, 6.0, 1.0];
/// FTS5's own constants.
const K1: f64 = 1.2;
const B: f64 = 0.75;
/// The most age can cost, and the age that costs half of it.
const RECENCY_PENALTY: f64 = 4.0;
const RECENCY_SPAN_MS: f64 = 90.0 * 86_400_000.0;

/// Words in a row. The last may be the start of a longer one, since it is still being typed.
type Phrase = Vec<String>;

/// Splits into words as the index does: letters and digits, without case or accents.
fn words(text: &str) -> Vec<String> {
    let folded: String = text
        .nfd()
        .filter(|character| !is_combining_mark(*character))
        .flat_map(char::to_lowercase)
        .collect();

    folded
        .split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

fn phrases(text: &str) -> Vec<Phrase> {
    text.split_whitespace()
        .map(words)
        .filter(|phrase| !phrase.is_empty())
        .collect()
}

fn count_phrase(phrase: &Phrase, words: &[String]) -> usize {
    let Some((last, before)) = phrase.split_last() else {
        return 0;
    };

    words
        .windows(phrase.len())
        .filter(|window| {
            window[..before.len()] == *before && window[before.len()].starts_with(last.as_str())
        })
        .count()
}

/// One message's searchable columns, in the order of [`WEIGHTS`].
struct Document<'a> {
    columns: [Vec<String>; 3],
    message: &'a Message,
}

impl<'a> Document<'a> {
    fn new(message: &'a Message) -> Self {
        Self {
            columns: [&message.subject, &message.from.address, &message.text]
                .map(|text| words(text)),
            message,
        }
    }

    fn length(&self) -> usize {
        self.columns.iter().map(Vec::len).sum()
    }

    /// Matches of a phrase, weighted by column.
    fn frequency(&self, phrase: &Phrase) -> f64 {
        self.columns
            .iter()
            .zip(WEIGHTS)
            .map(|(column, weight)| to_f64(count_phrase(phrase, column)) * weight)
            .sum()
    }
}

fn to_f64(count: usize) -> f64 {
    u32::try_from(count).map_or(f64::from(u32::MAX), f64::from)
}

/// The messages with every phrase and their scores. Lower is better.
fn score<'a>(messages: &'a [Message], phrases: &[Phrase]) -> Vec<(&'a Message, f64)> {
    let documents: Vec<_> = messages.iter().map(Document::new).collect();
    let total = to_f64(documents.len());
    let average = documents
        .iter()
        .map(|document| to_f64(document.length()))
        .sum::<f64>()
        / total.max(1.0);
    let weights: Vec<_> = phrases
        .iter()
        .map(|phrase| {
            let holding = documents
                .iter()
                .filter(|document| document.frequency(phrase) > 0.0)
                .count();
            let holding = to_f64(holding);

            ((total - holding + 0.5) / (holding + 0.5)).ln().max(1e-6)
        })
        .collect();

    documents
        .iter()
        .filter_map(|document| {
            let length = to_f64(document.length()) / average;
            let mut score = 0.0;

            for (phrase, weight) in phrases.iter().zip(&weights) {
                let frequency = document.frequency(phrase);

                if frequency == 0.0 {
                    return None;
                }

                score -=
                    weight * frequency * (K1 + 1.0) / (frequency + K1 * (1.0 - B + B * length));
            }

            Some((document.message, score))
        })
        .collect()
}

/// Whether a value holds what was typed, ignoring the case of plain letters.
pub(super) fn contains(value: &str, wanted: &str) -> bool {
    value
        .to_ascii_lowercase()
        .contains(&wanted.to_ascii_lowercase())
}

/// Filters on messages. One message must match them all, along with the text.
fn is_matching_message(message: &Message, request: &SearchRequest) -> bool {
    let is_received = request.received_from.is_none_or(|at| message.sent_at >= at)
        && request
            .received_before
            .is_none_or(|at| message.sent_at < at);

    is_received
        && request.filters.iter().all(|SearchFilter { field, value }| {
            let holds = |text: &str| contains(text, value);

            match field {
                SearchField::From => {
                    holds(&message.from.address) || message.from.name.as_deref().is_some_and(holds)
                }
                SearchField::To => message.to.iter().any(|address| holds(address)),
                SearchField::Subject => holds(&message.subject),
                SearchField::After
                | SearchField::Before
                | SearchField::Has
                | SearchField::Is
                | SearchField::Label => true,
            }
        })
}

/// Filters on conversations. A value that means nothing filters nothing.
fn is_matching_thread(conversation: &Conversation<'_>, filters: &[SearchFilter]) -> bool {
    let is_discarded = conversation.is_in_spam || conversation.is_in_trash;

    filters.iter().all(|SearchFilter { field, value }| {
        let value = value.to_lowercase();

        match (field, value.as_str()) {
            (SearchField::Is, "unread") => conversation.is_unread(),
            (SearchField::Is, "read") => !conversation.is_unread(),
            (SearchField::Is, "starred") => conversation.has(SystemLabel::Starred),
            (SearchField::Label, "inbox") => conversation.is_in_inbox,
            (SearchField::Label, "spam") => conversation.is_in_spam,
            (SearchField::Label, "trash") => conversation.is_in_trash,
            (SearchField::Label, "sent") => conversation.is_in_sent && !is_discarded,
            (SearchField::Label, "starred") => {
                conversation.has(SystemLabel::Starred) && !is_discarded
            }
            (SearchField::Label, label) => conversation.labels().iter().any(|id| {
                id.as_str().eq_ignore_ascii_case(label)
                    || id
                        .as_str()
                        .eq_ignore_ascii_case(&format!("{USER_LABEL_PREFIX}{label}"))
            }),
            (SearchField::Has, value) => {
                !value.starts_with("attach") || conversation.has_attachments()
            }
            _ => true,
        }
    })
}

impl FakeWorld {
    pub fn search(&self, request: &SearchRequest) -> Reply<SearchResults> {
        let limit = request
            .limit
            .unwrap_or(DEFAULT_LIMIT)
            .clamp(1, MAX_LIMIT)
            .try_into()
            .unwrap_or(usize::MAX);
        let filters = &request.filters;
        let wants_spam = filters.iter().any(|filter| {
            filter.field == SearchField::Label && filter.value.eq_ignore_ascii_case("spam")
        });
        let phrases = phrases(request.text.as_deref().unwrap_or_default());
        let scores = self.matching_messages(request, &phrases);

        let mut found: Vec<_> = self
            .conversations(&request.account_ids)
            .into_iter()
            .filter(|conversation| wants_spam || !conversation.is_in_spam)
            .filter(|conversation| !request.except_trash || !conversation.is_in_trash)
            .filter(|conversation| is_matching_thread(conversation, filters))
            .filter_map(|conversation| {
                let summary = conversation.summary();
                let key = summary.key();
                let best = scores
                    .iter()
                    .filter(|(message, _)| *message == key)
                    .map(|(_, score)| *score)
                    .reduce(f64::min)?;
                let rank = if phrases.is_empty() {
                    0.0
                } else {
                    best + self.age_penalty(summary.latest_at)
                };

                Some((rank, summary))
            })
            .collect();
        found.sort_by(|(left_rank, left), (right_rank, right)| {
            left_rank
                .total_cmp(right_rank)
                .then_with(|| right.latest_at.cmp(&left.latest_at))
                .then_with(|| left.key().cmp(&right.key()))
        });

        Ok(SearchResults {
            has_more: found.len() > limit,
            threads: found
                .into_iter()
                .take(limit)
                .map(|(_, summary)| summary)
                .collect(),
        })
    }

    fn matching_messages(
        &self,
        request: &SearchRequest,
        phrases: &[Phrase],
    ) -> Vec<(ThreadKey, f64)> {
        let scored = if phrases.is_empty() {
            self.messages.iter().map(|message| (message, 0.0)).collect()
        } else {
            score(&self.messages, phrases)
        };

        scored
            .into_iter()
            .filter(|(message, _)| {
                request.account_ids.contains(&message.account_id)
                    && is_matching_message(message, request)
            })
            .map(|(message, score)| (message.key(), score))
            .collect()
    }

    fn age_penalty(&self, latest_at: i64) -> f64 {
        #[allow(clippy::cast_precision_loss, reason = "an age in milliseconds fits")]
        let age = (self.now() - latest_at).max(0) as f64;

        RECENCY_PENALTY * (1.0 - 1.0 / (1.0 + age / RECENCY_SPAN_MS))
    }
}
