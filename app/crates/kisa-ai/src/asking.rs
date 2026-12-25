//! Answering a question from the mailbox.
//!
//! Codex and Claude Code call the tools of a [`Mailbox`] themselves. OpenCode generates text without
//! a session, which keeps mail out of its history, so there Kisa carries the calls: each answer of
//! the model is one step, and the next request holds what it asked for.

use std::sync::{Arc, Mutex, PoisonError};

use kisa_contracts::{
    AccountId, AiAnswer, AiModelSelection, AiProvider, AiQuestion, AiQuestionId, Reply,
};
use kisa_text::{utf16, whitespace};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::generation::{QuestionAnswer, QuestionStep, choose_model, generate, generate_with};
use crate::host::AiHost;
use crate::mail_server::MailServer;
use crate::mailbox::{Mailbox, Progress, Told};
use crate::prompts::{
    QUESTION_STEP_SYSTEM, QUESTION_SYSTEM, question_prompt, question_step_prompt,
};
use crate::providers::Providers;
use crate::writing::runtime_context;

const NOT_ALLOWED: &str = "Allow AI to read your mail in Settings to ask about it";
const DID_NOT_LOOK: &str = "The AI model answered without looking at your mail. Try again";
const NO_ANSWER: &str = "The AI model gave no answer. Try again";
const STOPPED: &str = "The question was stopped";

/// How often a model that is carried through is asked.
const MAX_STEPS: usize = 8;
const MAX_SEARCHES_AT_ONCE: usize = 3;
const MAX_READS_AT_ONCE: usize = 4;
/// Three sentences are far shorter. This keeps the bar on the screen.
const MAX_ANSWER_LENGTH: usize = 1_200;

pub(crate) async fn answer_question(
    host: &Arc<dyn AiHost>,
    providers: &Providers,
    question: AiQuestion,
    progress: Progress,
) -> Reply<AiAnswer> {
    let settings = host.settings().await?;
    if !settings.may_read_mailbox {
        return Err(NOT_ALLOWED.into());
    }
    let model = choose_model(&settings, question.model)?;
    let words = whitespace::trim(&question.question);
    let mailbox = Arc::new(Mailbox::new(host.clone(), question.account_ids, progress));

    let QuestionAnswer { answer, sources } = match model.provider {
        AiProvider::Codex | AiProvider::Claude => {
            let server = MailServer::start(mailbox.clone()).await?;
            let prompt = question_prompt(words, &runtime_context());
            generate_with(providers, &model, Some(&server), QUESTION_SYSTEM, &prompt).await?
        }
        AiProvider::Opencode => carry(providers, &model, &mailbox, words).await?,
    };

    if !mailbox.was_asked() {
        return Err(DID_NOT_LOOK.into());
    }
    let answer = whitespace::trim(&answer);
    if answer.is_empty() {
        return Err(NO_ANSWER.into());
    }
    let mut text = utf16::prefix(answer, MAX_ANSWER_LENGTH).to_owned();
    if text.len() < answer.len() {
        text.push('…');
    }
    Ok(AiAnswer {
        sources: mailbox.sources(&sources),
        text,
    })
}

async fn carry(
    providers: &Providers,
    model: &AiModelSelection,
    mailbox: &Mailbox,
    question: &str,
) -> Reply<QuestionAnswer> {
    let runtime = runtime_context();
    let mut steps: Vec<Value> = Vec::new();

    for step in 1..=MAX_STEPS {
        let is_last = step == MAX_STEPS;
        let prompt = question_step_prompt(question, &steps, is_last, &runtime);
        let next: QuestionStep = generate(providers, model, QUESTION_STEP_SYSTEM, &prompt).await?;

        if is_last || (next.searches.is_empty() && next.reads.is_empty()) {
            return Ok(QuestionAnswer {
                answer: next.answer,
                sources: next.sources,
            });
        }
        for search in next.searches.iter().take(MAX_SEARCHES_AT_ONCE) {
            let told = mailbox.search(search).await;
            steps.push(json!({ "search": search, "result": result(told) }));
        }
        for id in next.reads.iter().take(MAX_READS_AT_ONCE) {
            let told = mailbox.read(id).await;
            steps.push(json!({ "read": id, "result": result(told) }));
        }
    }
    Err(NO_ANSWER.into())
}

fn result(told: Told) -> Value {
    match told {
        Ok(json) => serde_json::from_str(&json).unwrap_or_default(),
        Err(refusal) => json!({ "error": refusal }),
    }
}

/// The questions that are being answered, so that each can be ended.
#[derive(Default)]
pub(crate) struct Questions(Arc<Mutex<Vec<Entry>>>);

struct Entry {
    account_ids: Vec<AccountId>,
    id: AiQuestionId,
    stop: CancellationToken,
}

/// Dropping it takes the question off the list.
pub(crate) struct Running {
    id: AiQuestionId,
    list: Arc<Mutex<Vec<Entry>>>,
    stop: CancellationToken,
}

impl Questions {
    pub fn start(&self, question: &AiQuestion) -> Running {
        let stop = CancellationToken::new();
        let entry = Entry {
            account_ids: question.account_ids.clone(),
            id: question.id,
            stop: stop.clone(),
        };
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(entry);

        Running {
            id: question.id,
            list: self.0.clone(),
            stop,
        }
    }

    pub fn stop(&self, id: AiQuestionId) {
        self.stop_where(|entry| entry.id == id);
    }

    pub fn stop_account(&self, account_id: &AccountId) {
        self.stop_where(|entry| entry.account_ids.contains(account_id));
    }

    fn stop_where(&self, is_meant: impl Fn(&Entry) -> bool) {
        let list = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for entry in list.iter().filter(|entry| is_meant(entry)) {
            entry.stop.cancel();
        }
    }
}

impl Running {
    /// Drops the work when it is stopped, which ends the tool it runs.
    pub async fn unless_stopped<T>(self, work: impl Future<Output = Reply<T>>) -> Reply<T> {
        self.stop
            .run_until_cancelled(work)
            .await
            .unwrap_or_else(|| Err(STOPPED.into()))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let mut list = self.list.lock().unwrap_or_else(PoisonError::into_inner);
        list.retain(|entry| entry.id != self.id);
    }
}
