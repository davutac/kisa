//! Writing help through the command-line tools the user has installed.

use crate::EpochMs;
use crate::ids::{AccountId, WritingStyleId};
use crate::mail::{MAX_SUBJECT_LENGTH, SearchFilter, ThreadKey, ThreadSummary};
use crate::validation::{
    Validity, at_most, at_most_if_given, not_empty, not_empty_if_given, require,
};

pub const MAX_AI_INSTRUCTIONS_LENGTH: usize = 10_000;
pub const MAX_AI_OPERATION_INSTRUCTIONS_LENGTH: usize = 4_000;
pub const MAX_AI_DRAFT_BODY_LENGTH: usize = 200_000;
pub const MAX_AI_SEARCH_LENGTH: usize = 500;
pub const MAX_AI_QUESTION_LENGTH: usize = 1_000;

named_enum! {
    /// In the order lists show them.
    pub enum AiProvider {
        Codex = "codex",
        Claude = "claude",
        Opencode = "opencode",
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AiModelSelection {
    pub model: String,
    pub provider: AiProvider,
    pub reasoning: Option<String>,
}

impl AiModelSelection {
    pub fn validate(&self) -> Validity {
        not_empty(&self.model)?;
        not_empty_if_given(self.reasoning.as_deref())
    }
}

/// The model chosen for each provider. OpenCode has no default of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiProviderModels {
    pub claude: String,
    pub codex: String,
    pub opencode: Option<String>,
}

impl Default for AiProviderModels {
    fn default() -> Self {
        Self {
            claude: "claude-sonnet-5".into(),
            codex: "gpt-5.6-luna".into(),
            opencode: None,
        }
    }
}

/// The reasoning effort chosen for each provider; `None` leaves it to the provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiProviderReasoning {
    pub claude: Option<String>,
    pub codex: Option<String>,
    pub opencode: Option<String>,
}

impl Default for AiProviderReasoning {
    fn default() -> Self {
        Self {
            claude: None,
            codex: Some("low".into()),
            opencode: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiReasoningOption {
    pub description: Option<String>,
    pub id: String,
    pub is_default: bool,
    pub label: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiModel {
    pub id: String,
    pub is_default: bool,
    pub name: String,
    pub option_label: Option<String>,
    pub reasoning_options: Vec<AiReasoningOption>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiAuthentication {
    Authenticated,
    Unauthenticated,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiProviderStatus {
    pub auth_email: Option<String>,
    pub auth_label: Option<String>,
    pub authentication: AiAuthentication,
    pub error: Option<String>,
    pub installed: bool,
    pub message: Option<String>,
    pub models: Vec<AiModel>,
    pub provider: AiProvider,
    pub version: Option<String>,
}

/// The defaults have blank instructions; the texts a blank one stands for are in `kisa-shared`.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct AiSettings {
    pub active_provider: Option<AiProvider>,
    pub cleanup_user_instructions: String,
    /// The user agreed that a model searches and reads their mail to answer questions. Without it
    /// the service refuses them.
    pub may_read_mailbox: bool,
    pub provider_models: AiProviderModels,
    pub provider_reasoning: AiProviderReasoning,
    pub reply_user_instructions: String,
    pub summary_user_instructions: String,
}

redacted_debug!(AiSettings {
    active_provider,
    may_read_mailbox,
    provider_models,
    provider_reasoning
});

impl AiSettings {
    pub fn validate(&self) -> Validity {
        at_most(&self.cleanup_user_instructions, MAX_AI_INSTRUCTIONS_LENGTH)?;
        at_most(&self.reply_user_instructions, MAX_AI_INSTRUCTIONS_LENGTH)?;
        at_most(&self.summary_user_instructions, MAX_AI_INSTRUCTIONS_LENGTH)?;
        not_empty(&self.provider_models.claude)?;
        not_empty(&self.provider_models.codex)?;
        not_empty_if_given(self.provider_models.opencode.as_deref())?;
        not_empty_if_given(self.provider_reasoning.claude.as_deref())?;
        not_empty_if_given(self.provider_reasoning.codex.as_deref())?;
        not_empty_if_given(self.provider_reasoning.opencode.as_deref())
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct AiReplyRequest {
    pub key: ThreadKey,
    pub instructions: Option<String>,
    /// `None` uses the settings' choice.
    pub model: Option<AiModelSelection>,
    /// `None` lets the model choose the one that fits.
    pub style: Option<WritingStyleId>,
}

redacted_debug!(AiReplyRequest { key, model, style });

impl AiReplyRequest {
    pub fn validate(&self) -> Validity {
        validate_operation(self.instructions.as_deref(), self.model.as_ref())
    }
}

/// A new email to write from what the user jotted down.
#[derive(Clone, PartialEq, Eq)]
pub struct AiEmailRequest {
    /// `None` uses the settings' choice.
    pub model: Option<AiModelSelection>,
    /// What the email should say, in any order and however rough.
    pub notes: String,
    /// The user's own subject, which the email is to fit. Blank asks for one.
    pub subject: String,
    /// `None` lets the model choose the one that fits.
    pub style: Option<WritingStyleId>,
}

redacted_debug!(AiEmailRequest { model, style });

impl AiEmailRequest {
    pub fn validate(&self) -> Validity {
        not_empty(self.notes.trim())?;
        at_most(&self.subject, MAX_SUBJECT_LENGTH)?;
        validate_operation(Some(&self.notes), self.model.as_ref())
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct AiCleanupRequest {
    pub body: String,
    pub instructions: Option<String>,
    /// `None` uses the settings' choice.
    pub model: Option<AiModelSelection>,
    pub subject: String,
}

redacted_debug!(AiCleanupRequest { model });

impl AiCleanupRequest {
    pub fn validate(&self) -> Validity {
        at_most(&self.body, MAX_AI_DRAFT_BODY_LENGTH)?;
        at_most(&self.subject, MAX_SUBJECT_LENGTH)?;
        validate_operation(self.instructions.as_deref(), self.model.as_ref())
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct AiWrittenReply {
    pub body: String,
    /// The one it is written in, if there are any.
    pub style: Option<WritingStyleId>,
}

redacted_debug!(AiWrittenReply { style });

/// An email as a model wrote it or cleaned it up.
#[derive(Clone, PartialEq, Eq)]
pub struct AiWrittenDraft {
    pub body: String,
    /// The one it is written in. A draft that was cleaned up has none.
    pub style: Option<WritingStyleId>,
    pub subject: String,
}

redacted_debug!(AiWrittenDraft { style });

impl AiWrittenDraft {
    /// What a provider answers is checked like a request.
    pub fn validate(&self) -> Validity {
        at_most(&self.subject, MAX_SUBJECT_LENGTH)
    }
}

/// What a model has to say about a conversation, in whatever form it found fitting. All of it is plain
/// text. Mail a stranger wrote may speak through it, so nothing in it is made a link.
#[derive(Clone, PartialEq, Eq)]
pub struct AiThreadSummary {
    /// Whether some of the conversation's text was too long or could not be loaded.
    pub is_partial: bool,
    pub lines: Vec<AiSummaryLine>,
}

redacted_debug!(AiThreadSummary { is_partial });

#[derive(Clone, PartialEq, Eq)]
pub enum AiSummaryLine {
    Heading(String),
    Paragraph(String),
    /// Of a list.
    Point(String),
}

impl std::fmt::Debug for AiSummaryLine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Heading(_) => "Heading(..)",
            Self::Paragraph(_) => "Paragraph(..)",
            Self::Point(_) => "Point(..)",
        })
    }
}

/// A list of mail the user wants to see, as the search bar holds it: days are written `2026-03-01`.
#[derive(Clone, PartialEq, Eq)]
pub struct AiSearch {
    pub filters: Vec<SearchFilter>,
    pub text: String,
}

redacted_debug!(AiSearch {});

impl AiSearch {
    /// What a provider answers is checked like a request.
    pub fn validate(&self) -> Validity {
        self.filters.iter().try_for_each(|filter| {
            not_empty(&filter.value)?;
            at_most(&filter.value, MAX_AI_SEARCH_LENGTH)
        })?;
        at_most(&self.text, MAX_AI_SEARCH_LENGTH)
    }
}

/// Tells one question from the next, for as long as Kisa runs. Who asks makes it up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AiQuestionId(pub u64);

/// What the user asks about the mail of some accounts: a question, or which mail to list. A model
/// works it out, searching and reading the mail as it needs.
#[derive(Clone, PartialEq, Eq)]
pub struct AiQuestion {
    /// Whose mail it may look at.
    pub account_ids: Vec<AccountId>,
    /// It finds only what matches these as well: they are in the search bar beside the question.
    pub filters: Vec<SearchFilter>,
    pub received_before: Option<EpochMs>,
    pub received_from: Option<EpochMs>,
    pub id: AiQuestionId,
    /// `None` uses the settings' choice.
    pub model: Option<AiModelSelection>,
    pub question: String,
}

redacted_debug!(AiQuestion {
    account_ids,
    id,
    model
});

impl AiQuestion {
    pub fn validate(&self) -> Validity {
        require(!self.account_ids.is_empty())?;
        not_empty(&self.question)?;
        at_most(&self.question, MAX_AI_QUESTION_LENGTH)?;
        self.model
            .as_ref()
            .map_or(Ok(()), AiModelSelection::validate)
    }
}

/// What the model does for a question now.
#[derive(Clone, PartialEq, Eq)]
pub enum AiQuestionStep {
    Searching,
    /// It reads a conversation, whose latest message is from this sender.
    Reading {
        from: String,
    },
}

impl std::fmt::Debug for AiQuestionStep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Searching => "Searching",
            Self::Reading { .. } => "Reading { .. }",
        })
    }
}

#[derive(Clone, PartialEq)]
pub enum AiAnswer {
    /// The user wants to see mail that these filters describe.
    List(AiSearch),
    Text {
        /// The conversations the model says it rests on, among those it was given.
        sources: Vec<ThreadSummary>,
        /// Plain. Mail a stranger wrote may speak through it, so nothing in it is made a link.
        text: String,
    },
}

impl std::fmt::Debug for AiAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::List(_) => "List(..)",
            Self::Text { .. } => "Text { .. }",
        })
    }
}

fn validate_operation(instructions: Option<&str>, model: Option<&AiModelSelection>) -> Validity {
    at_most_if_given(instructions, MAX_AI_OPERATION_INSTRUCTIONS_LENGTH)?;
    model.map_or(Ok(()), AiModelSelection::validate)
}
