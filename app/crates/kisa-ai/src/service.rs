//! The way in.

use std::sync::Arc;

use kisa_contracts::{
    AccountId, AiAnswer, AiCleanedDraft, AiCleanupRequest, AiProviderStatus, AiQuestion,
    AiQuestionId, AiQuestionStep, AiReplyRequest, AiSearch, AiSearchRequest, LabelId, Reply,
    ThreadId, ThreadKey, fallback,
};

use crate::asking::{Questions, answer_question};
use crate::categorization::Categorizer;
use crate::diagnostics::Diagnostics;
use crate::environment::ToolEnvironment;
use crate::host::AiHost;
use crate::process::Tools;
use crate::providers::Providers;
use crate::queue::Queue;
use crate::search::read_search;
use crate::writing::{clean_up_draft, write_reply};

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
    pub async fn generate_reply(&self, request: AiReplyRequest) -> Reply<String> {
        request
            .validate()
            .map_err(|_| fallback::GENERATE_EMAIL_REPLY)?;
        let work = write_reply(self.host.as_ref(), &self.providers, request);
        let reply = self
            .unless_quitting(fallback::GENERATE_EMAIL_REPLY, work)
            .await;
        self.log_failure("Reply generation", reply)
    }

    /// Rewrites a draft. Nothing is saved or sent.
    pub async fn clean_up_draft(&self, request: AiCleanupRequest) -> Reply<AiCleanedDraft> {
        request
            .validate()
            .map_err(|_| fallback::CLEANUP_EMAIL_DRAFT)?;
        let work = clean_up_draft(self.host.as_ref(), &self.providers, request);
        let reply = self
            .unless_quitting(fallback::CLEANUP_EMAIL_DRAFT, work)
            .await;
        self.log_failure("Draft cleanup", reply)
    }

    /// Reads what a search in plain words asks for. Searches nothing and looks at no mail.
    pub async fn read_search(&self, request: AiSearchRequest) -> Reply<AiSearch> {
        request.validate().map_err(|_| fallback::READ_SEARCH)?;
        let work = read_search(self.host.as_ref(), &self.providers, request);
        let reply = self.unless_quitting(fallback::READ_SEARCH, work).await;
        self.log_failure("Search reading", reply)
    }

    /// Answers a question from the accounts' mail, and tells `progress` what the model looks at. It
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

    /// Adds fitting labels to a conversation and answers which.
    pub async fn categorize_thread(&self, key: ThreadKey) -> Reply<Vec<LabelId>> {
        let work = self.categorizer.categorize(&key);
        let reply = self
            .unless_quitting(fallback::CATEGORIZE_THREAD, work)
            .await;
        self.log_failure("Thread categorization", reply)
    }

    /// Takes conversations that new mail just started, never ones found by a first sync or by
    /// indexing. They are categorized in the background if the user turned that on for the
    /// account. Must be called on the async runtime.
    pub fn new_conversations(&self, account_id: &AccountId, thread_ids: &[ThreadId]) {
        self.new_conversations.add(account_id, thread_ids);
    }

    /// Drops the account's waiting conversations and ends the running one, and every question about
    /// its mail. Disconnecting waits for
    /// this before it deletes the account's mail.
    pub async fn cancel_account(&self, account_id: &AccountId) {
        self.questions.stop_account(account_id);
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
