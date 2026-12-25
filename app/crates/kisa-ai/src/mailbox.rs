//! The two ways a model may look at mail, for one question: searching and reading.
//!
//! This is all it can do, whoever carries its calls. It sees the accounts of the question and never
//! Spam or Trash, it can only read what one of its searches found, and what it is given of it is
//! limited in all. Nothing here changes mail or marks it read.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use kisa_contracts::{
    AiQuestion, AiQuestionStep, EpochMs, SearchField, SearchFilter, SearchRequest, ThreadSummary,
};
use kisa_text::address::to_displayed_mailbox;
use kisa_text::{utf16, whitespace};
use serde::{Deserialize, Serialize};
use tokio::time::timeout;

use crate::context::{MAX_CHARACTERS, MAX_MESSAGES, bounded};
use crate::host::AiHost;

const MAX_CALLS: usize = 20;
const MAX_FOUND: u32 = 20;
/// Codex cuts the middle out of a longer result without a word.
const MAX_CONVERSATION_CHARACTERS: usize = 20_000;
const MAX_VALUE_LENGTH: usize = 200;
/// Mail that is not cached yet is worth a short wait, and no more.
const FETCH_TIMEOUT: Duration = Duration::from_secs(10);

const LIMIT_REACHED: &str =
    "The limit for this question is reached. Answer with the mail you already have.";
const NOT_SEARCHED: &str = "The search failed.";
const NOT_READ: &str = "The conversation could not be read.";
const NOT_FOUND: &str = "No search of this question found a conversation with this id.";
const WRONG_DAY: &str = "Days are written YYYY-MM-DD, and after comes before before.";

pub(crate) type Progress = Box<dyn Fn(AiQuestionStep) + Send + Sync>;

/// What a model asks for. Blank is for what does not apply.
#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct MailSearch {
    pub text: String,
    pub from: String,
    pub to: String,
    pub after: String,
    pub before: String,
}

/// What a model is told of a call: JSON, or why there is none, in words of Kisa's.
pub(crate) type Told = Result<String, &'static str>;

pub(crate) struct Mailbox {
    /// Whose mail, and what every search has to match beside what the model asks for.
    within: SearchRequest,
    host: Arc<dyn AiHost>,
    progress: Progress,
    time_zone: TimeZone,
    given: Mutex<Given>,
}

struct Given {
    calls: usize,
    /// How much more the model may be given.
    characters: usize,
    /// What its searches found. The model knows a conversation by its position here, so it can name
    /// no other, and never sees an id of the account's.
    found: Vec<ThreadSummary>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Found {
    conversations: Vec<FoundConversation>,
    more_were_found: bool,
}

#[derive(Serialize)]
struct FoundConversation {
    id: String,
    from: String,
    subject: String,
    date: String,
    snippet: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Conversation {
    earlier_messages_omitted: bool,
    messages: Vec<Message>,
}

#[derive(Serialize)]
struct Message {
    date: String,
    from: String,
    to: Vec<String>,
    subject: String,
    body: String,
}

impl Mailbox {
    pub fn new(host: Arc<dyn AiHost>, question: &AiQuestion, progress: Progress) -> Self {
        Self {
            within: SearchRequest {
                account_ids: question.account_ids.clone(),
                except_trash: true,
                filters: question.filters.clone(),
                limit: Some(MAX_FOUND),
                received_before: question.received_before,
                received_from: question.received_from,
                text: None,
            },
            host,
            progress,
            time_zone: TimeZone::system(),
            given: Mutex::new(Given {
                calls: 0,
                characters: MAX_CHARACTERS,
                found: Vec::new(),
            }),
        }
    }

    /// Whether the model looked at all. One that did not cannot know the answer.
    pub fn was_asked(&self) -> bool {
        self.given().calls > 0
    }

    pub async fn search(&self, search: &MailSearch) -> Told {
        self.count_call()?;
        (self.progress)(AiQuestionStep::Searching);

        let results = self
            .host
            .search(self.request(search)?)
            .await
            .map_err(|_| NOT_SEARCHED)?;

        let mut given = self.given();
        let mut left = given.characters;
        let mut conversations = Vec::new();
        for thread in &results.threads {
            let mut row = FoundConversation {
                id: String::new(),
                from: thread.from.clone(),
                subject: thread.subject.clone(),
                date: self.written(thread.latest_at),
                snippet: thread.snippet.clone(),
            };
            let length =
                utf16::len(&row.from) + utf16::len(&row.subject) + utf16::len(&row.snippet);
            let Some(rest) = left.checked_sub(length) else {
                break;
            };
            left = rest;
            row.id = given.id_of(thread);
            conversations.push(row);
        }
        if conversations.is_empty() && !results.threads.is_empty() {
            return Err(LIMIT_REACHED);
        }
        given.characters = left;

        Ok(json(&Found {
            more_were_found: results.has_more || conversations.len() < results.threads.len(),
            conversations,
        }))
    }

    pub async fn read(&self, id: &str) -> Told {
        self.count_call()?;
        let thread = self.given().thread(id).cloned().ok_or(NOT_FOUND)?;
        let from = to_displayed_mailbox(&thread.from);
        (self.progress)(AiQuestionStep::Reading {
            from: from.name.unwrap_or(from.address),
        });

        let key = thread.key();
        let cached = || async {
            let conversation = self.host.cached_conversation(&key, MAX_MESSAGES).await;
            conversation.ok().flatten().ok_or(NOT_READ)
        };
        let mut conversation = cached().await?;
        let is_missing_text = |message: &crate::host::CachedMessage| message.body.is_none();
        if conversation.messages.iter().any(is_missing_text) {
            let _ = timeout(FETCH_TIMEOUT, self.host.fetch_bodies(&key)).await;
            conversation = cached().await?;
        }

        let mut given = self.given();
        if given.characters == 0 {
            return Err(LIMIT_REACHED);
        }
        let context = bounded(
            conversation,
            given.characters.min(MAX_CONVERSATION_CHARACTERS),
        );
        let length: usize = context
            .messages
            .iter()
            .map(|message| utf16::len(&message.body))
            .sum();
        given.characters = given.characters.saturating_sub(length);

        Ok(json(&Conversation {
            earlier_messages_omitted: context.omitted_earlier_messages,
            messages: context
                .messages
                .into_iter()
                .map(|message| Message {
                    date: self.written(message.sent_at),
                    from: message.from,
                    to: message.to,
                    subject: message.subject,
                    body: message.body,
                })
                .collect(),
        }))
    }

    /// The conversations an answer names, each once. An id that no search gave is left out.
    pub fn sources(&self, ids: &[String]) -> Vec<ThreadSummary> {
        let given = self.given();
        let mut sources: Vec<ThreadSummary> = Vec::new();

        for thread in ids.iter().filter_map(|id| given.thread(id)) {
            if !sources.iter().any(|source| source.key() == thread.key()) {
                sources.push(thread.clone());
            }
        }
        sources
    }

    fn given(&self) -> MutexGuard<'_, Given> {
        self.given.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn count_call(&self) -> Result<(), &'static str> {
        let mut given = self.given();
        if given.calls == MAX_CALLS {
            return Err(LIMIT_REACHED);
        }
        given.calls += 1;
        Ok(())
    }

    fn request(&self, search: &MailSearch) -> Result<SearchRequest, &'static str> {
        let (after, before) = (day(&search.after)?, day(&search.before)?);
        if let (Some(after), Some(before)) = (after, before)
            && after >= before
        {
            return Err(WRONG_DAY);
        }
        let mut request = self.within.clone();
        let asked = [
            (SearchField::From, &search.from),
            (SearchField::To, &search.to),
        ]
        .into_iter()
        .map(|(field, value)| (field, short(value)))
        .filter(|(_, value)| !value.is_empty())
        .map(|(field, value)| SearchFilter {
            field,
            value: value.to_owned(),
        });
        request.filters.extend(asked);
        request.text = Some(short(&search.text).to_owned());
        request.received_from = request.received_from.max(self.start_of(after)?);
        request.received_before = match (request.received_before, self.start_of(before)?) {
            (Some(within), Some(before)) => Some(within.min(before)),
            (within, before) => within.or(before),
        };
        Ok(request)
    }

    fn start_of(&self, day: Option<Date>) -> Result<Option<EpochMs>, &'static str> {
        day.map(|day| {
            day.to_zoned_datetime(self.time_zone.clone())
                .map(|start| start.timestamp().as_millisecond())
                .map_err(|_| WRONG_DAY)
        })
        .transpose()
    }

    /// In the user's time, as `2026-06-09 14:05`.
    fn written(&self, at: EpochMs) -> String {
        Timestamp::from_millisecond(at).map_or_else(
            |_| String::new(),
            |at| {
                at.to_zoned_datetime(self.time_zone.clone())
                    .strftime("%Y-%m-%d %H:%M")
                    .to_string()
            },
        )
    }
}

impl Given {
    /// The same for a conversation however often it is found.
    fn id_of(&mut self, thread: &ThreadSummary) -> String {
        let known = self
            .found
            .iter()
            .position(|found| found.key() == thread.key());
        let at = known.unwrap_or_else(|| {
            self.found.push(thread.clone());
            self.found.len() - 1
        });
        format!("c{}", at + 1)
    }

    fn thread(&self, id: &str) -> Option<&ThreadSummary> {
        let number: usize = id.strip_prefix('c')?.parse().ok()?;
        self.found.get(number.checked_sub(1)?)
    }
}

fn day(value: &str) -> Result<Option<Date>, &'static str> {
    match whitespace::trim(value) {
        "" => Ok(None),
        value => value.parse().map(Some).map_err(|_| WRONG_DAY),
    }
}

fn short(value: &str) -> &str {
    whitespace::trim(utf16::prefix(value, MAX_VALUE_LENGTH))
}

fn json(value: &impl Serialize) -> String {
    serde_json::to_string(value).expect("text, numbers and lists can be written as JSON")
}
