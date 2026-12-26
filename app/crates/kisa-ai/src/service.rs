//! The way in.

use std::sync::Arc;

use kisa_contracts::{
    AccountId, AiAnswer, AiCleanupRequest, AiEmailRequest, AiProviderStatus, AiQuestion,
    AiQuestionId, AiQuestionStep, AiReplyRequest, AiThreadSummary, AiWrittenDraft, AiWrittenReply,
    LabelId, LearnStylesRequest, Reply, StyleLessonId, ThreadId, ThreadKey, fallback,
};
use tokio_util::sync::CancellationToken;

use crate::asking::{Questions, answer_question};
use crate::categorization::Categorizer;
use crate::diagnostics::Diagnostics;
use crate::environment::ToolEnvironment;
use crate::host::AiHost;
use crate::process::Tools;
use crate::providers::Providers;
use crate::queue::Queue;
use crate::styles::{Lessons, StyleLearned, learn_styles};
use crate::summary::{Summaries, summarize};
use crate::writing::{clean_up_draft, write_email, write_reply};

#[derive(Debug)]
pub struct AiOptions {
    /// Told to Codex.
    pub app_version: String,
    /// Whether to log why a tool failed, in the provider's words. Off in the app people use.
    pub is_development: bool,
    pub environment: ToolEnvironment,
}

/// AI writing and categorization. Every future may be dropped, which ends the tool it runs.
pub struct AiService {
    host: Arc<dyn AiHost>,
    providers: Arc<Providers>,
    categorizer: Arc<Categorizer>,
    new_conversations: Queue,
    questions: Questions,
    lessons: Lessons,
    summaries: Summaries,
}

impl AiService {
    /// Starts nothing: the first request looks for the tools.
    pub fn new(options: AiOptions, host: Arc<dyn AiHost>) -> Self {
        let diagnostics = Diagnostics {
            enabled: options.is_development,
        };
        let providers = Arc::new(Providers {
            tools: Tools::new(options.environment),
            diagnostics,
            app_version: options.app_version,
        });
        let categorizer = Arc::new(Categorizer::new(host.clone(), providers.clone()));
        let automatic = categorizer.clone();
        let new_conversations = Queue::new(move |key| {
            let categorizer = automatic.clone();

            Box::pin(async move {
                if let Err(error) = categorizer.categorize_new(&key).await {
                    diagnostics.operation_failed("Automatic thread categorization", &error);
                    tracing::warn!(
                        "automatic categorization attempt ended without applying all labels"
                    );
                }
            })
        });

        Self {
            host,
            providers,
            categorizer,
            new_conversations,
            questions: Questions::default(),
            lessons: Lessons::default(),
            summaries: Summaries::default(),
        }
    }

    /// What each tool can do now, in the order of `AiProvider`.
    pub async fn list_providers(&self) -> Reply<Vec<AiProviderStatus>> {
        self.unless_quitting(fallback::LIST_AI_PROVIDERS, async {
            Ok(self.providers.statuses().await)
        })
        .await
    }

    /// Writes the body of a reply. Nothing is saved or sent.
    pub async fn generate_reply(&self, request: AiReplyRequest) -> Reply<AiWrittenReply> {
        request
            .validate()
            .map_err(|_| fallback::GENERATE_EMAIL_REPLY)?;
        let work = write_reply(self.host.as_ref(), &self.providers, request);
        let reply = self
            .unless_quitting(fallback::GENERATE_EMAIL_REPLY, work)
            .await;
        self.log_failure("Reply generation", reply)
    }

    /// Writes a new email from the user's notes. Nothing is saved or sent.
    pub async fn generate_email(&self, request: AiEmailRequest) -> Reply<AiWrittenDraft> {
        request.validate().map_err(|_| fallback::GENERATE_EMAIL)?;
        let work = write_email(self.host.as_ref(), &self.providers, request);
        let reply = self.unless_quitting(fallback::GENERATE_EMAIL, work).await;
        self.log_failure("Email generation", reply)
    }

    /// Rewrites a draft. Nothing is saved or sent.
    pub async fn clean_up_draft(&self, request: AiCleanupRequest) -> Reply<AiWrittenDraft> {
        request
            .validate()
            .map_err(|_| fallback::CLEANUP_EMAIL_DRAFT)?;
        let work = clean_up_draft(self.host.as_ref(), &self.providers, request);
        let reply = self
            .unless_quitting(fallback::CLEANUP_EMAIL_DRAFT, work)
            .await;
        self.log_failure("Draft cleanup", reply)
    }

    /// Answers a question from the accounts' mail, or says which mail to list, and tells `progress` what the model looks at. It
    /// is refused unless the user has agreed to that in Settings.
    pub async fn answer_question(
        &self,
        question: AiQuestion,
        progress: impl Fn(AiQuestionStep) + Send + Sync + 'static,
    ) -> Reply<AiAnswer> {
        question.validate().map_err(|_| fallback::ASK_MAILBOX)?;
        let running = self.questions.start(&question);
        let work = answer_question(&self.host, &self.providers, question, Box::new(progress));
        let reply = self
            .unless_quitting(fallback::ASK_MAILBOX, running.unless_stopped(work))
            .await;
        self.log_failure("Question about the mailbox", reply)
    }

    /// Ends a question with the tool that answers it.
    pub fn stop_question(&self, id: AiQuestionId) {
        self.questions.stop(id);
    }

    /// Learns how the user writes from mail they sent, and lets `save` keep it. One at a time: another
    /// one ends it. `save` has to ask the token as it writes, since a write that has started is not
    /// ended by dropping it.
    pub async fn learn_styles<T, S>(
        &self,
        request: LearnStylesRequest,
        save: impl FnOnce(Vec<StyleLearned>, CancellationToken) -> S,
    ) -> Reply<T>
    where
        S: Future<Output = Reply<T>>,
    {
        request.validate().map_err(|_| fallback::LEARN_STYLES)?;
        let (id, account_ids) = (request.id, request.account_ids.clone());
        let work = self.lessons.run(id, account_ids, |stop| async {
            let learned = learn_styles(self.host.as_ref(), &self.providers, request).await?;
            save(learned, stop).await
        });
        let reply = self.unless_quitting(fallback::LEARN_STYLES, work).await;
        self.log_failure("Learning writing styles", reply)
    }

    pub fn stop_learning_styles(&self, id: StyleLessonId) {
        self.lessons.stop(id);
    }

    /// Adds fitting labels to a conversation and answers which.
    pub async fn categorize_thread(&self, key: ThreadKey) -> Reply<Vec<LabelId>> {
        let work = self.categorizer.categorize(&key);
        let reply = self
            .unless_quitting(fallback::CATEGORIZE_THREAD, work)
            .await;
        self.log_failure("Thread categorization", reply)
    }

    /// Summarizes a conversation. Nothing is saved or changed.
    pub async fn summarize_thread(&self, key: ThreadKey) -> Reply<AiThreadSummary> {
        let work = summarize(self.host.as_ref(), &self.providers, &key);
        let work = self.summaries.unless_disconnected(&key.account_id, work);
        let reply = self.unless_quitting(fallback::SUMMARIZE_THREAD, work).await;
        self.log_failure("Thread summary", reply)
    }

    /// Takes conversations that new mail just started, never ones found by a first sync or by
    /// indexing. They are categorized in the background if the user turned that on for the
    /// account. Must be called on the async runtime.
    pub fn new_conversations(&self, account_id: &AccountId, thread_ids: &[ThreadId]) {
        self.new_conversations.add(account_id, thread_ids);
    }

    /// Drops the account's waiting conversations and ends the running one, and every question about
    /// its mail, every summary of it and what is being learned from it. Disconnecting waits for
    /// this before it deletes the account's mail.
    pub async fn cancel_account(&self, account_id: &AccountId) {
        self.questions.stop_account(account_id);
        self.lessons.stop_account(account_id);
        self.summaries.stop_account(account_id);
        self.new_conversations.cancel_account(account_id).await;
    }

    /// Ends everything for good; returns once no tool is left running. Called when Kisa quits,
    /// while the mail engine still works. OpenCode's shared service is not Kisa's and stays.
    pub async fn stop(&self) {
        self.new_conversations.stop().await;
        self.providers.tools.shut_down().await;
    }

    async fn unless_quitting<T>(
        &self,
        fallback: &'static str,
        work: impl Future<Output = Reply<T>>,
    ) -> Reply<T> {
        self.providers
            .tools
            .unless_quitting(work)
            .await
            .unwrap_or_else(|| Err(fallback.into()))
    }

    fn log_failure<T>(&self, operation: &str, reply: Reply<T>) -> Reply<T> {
        reply.inspect_err(|error| {
            self.providers
                .diagnostics
                .operation_failed(operation, error);
        })
    }
}
