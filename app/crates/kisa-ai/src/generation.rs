//! Asking a provider for text of a fixed shape.

use kisa_contracts::{AiModelSelection, AiProvider, AiSettings, Reply, UserError};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::mail_server::MailServer;
use crate::mailbox::MailSearch;
use crate::providers::Providers;

/// An answer, and the JSON schema a provider is held to. Codex refuses an object schema that
/// does not forbid additional properties. The schemas say no more than the types do, since
/// providers support only parts of JSON Schema; stricter rules are applied to the answer here.
///
/// An answer is text for the user, so none has `Debug`.
pub(crate) trait Answer: DeserializeOwned {
    const SCHEMA: &'static str;
}

#[derive(Deserialize)]
pub(crate) struct ReplyAnswer {
    pub body: String,
}

impl Answer for ReplyAnswer {
    const SCHEMA: &'static str = r#"{"type":"object","properties":{"body":{"type":"string"}},"required":["body"],"additionalProperties":false}"#;
}

#[derive(Deserialize)]
pub(crate) struct DraftAnswer {
    pub body: String,
    pub subject: String,
}

impl Answer for DraftAnswer {
    const SCHEMA: &'static str = r#"{"type":"object","properties":{"body":{"type":"string"},"subject":{"type":"string"}},"required":["body","subject"],"additionalProperties":false}"#;
}

/// An answer of a model that had styles to write in. It names the style first, so that it chooses one
/// before it writes.
#[derive(Deserialize)]
pub(crate) struct Styled<A> {
    #[serde(default)]
    pub style: String,
    #[serde(flatten)]
    pub written: A,
}

impl Answer for Styled<ReplyAnswer> {
    const SCHEMA: &'static str = r#"{"type":"object","properties":{"style":{"type":"string"},"body":{"type":"string"}},"required":["style","body"],"additionalProperties":false}"#;
}

impl Answer for Styled<DraftAnswer> {
    const SCHEMA: &'static str = r#"{"type":"object","properties":{"style":{"type":"string"},"body":{"type":"string"},"subject":{"type":"string"}},"required":["style","body","subject"],"additionalProperties":false}"#;
}

#[derive(Deserialize)]
pub(crate) struct StylesAnswer {
    pub styles: Vec<LearnedAnswer>,
}

/// It lists the emails that fit before it describes them.
#[derive(Deserialize)]
pub(crate) struct LearnedAnswer {
    pub id: String,
    pub emails: Vec<String>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub instructions: String,
    #[serde(default)]
    pub examples: Vec<String>,
}

impl Answer for StylesAnswer {
    const SCHEMA: &'static str = r#"{"type":"object","properties":{"styles":{"type":"array","items":{"type":"object","properties":{"id":{"type":"string"},"emails":{"type":"array","items":{"type":"string"}},"name":{"type":"string"},"instructions":{"type":"string"},"examples":{"type":"array","items":{"type":"string"}}},"required":["id","emails","name","instructions","examples"],"additionalProperties":false}}},"required":["styles"],"additionalProperties":false}"#;
}

#[derive(Deserialize)]
pub(crate) struct CategorizationAnswer {
    #[serde(rename = "labelIds")]
    pub label_ids: Vec<String>,
}

impl Answer for CategorizationAnswer {
    const SCHEMA: &'static str = r#"{"type":"object","properties":{"labelIds":{"type":"array","items":{"type":"string"}}},"required":["labelIds"],"additionalProperties":false}"#;
}

/// Each line is a paragraph, or a heading or a point by how it starts. As one text, some models end it
/// with a stray tag and seldom make lines at all. The model names the language first, or it may write in
/// another one than the conversation is in.
#[derive(Deserialize)]
pub(crate) struct SummaryAnswer {
    pub lines: Vec<String>,
}

impl Answer for SummaryAnswer {
    const SCHEMA: &'static str = r#"{"type":"object","properties":{"language":{"type":"string"},"lines":{"type":"array","items":{"type":"string"}}},"required":["language","lines"],"additionalProperties":false}"#;
}

/// The filters of a list. Blank or `false` for what the question did not ask for, which a model that
/// is not held to the schema sometimes leaves out.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct ListFilters {
    pub after: String,
    pub before: String,
    pub from: String,
    pub has_attachment: bool,
    pub is_starred: bool,
    pub subject: String,
    pub text: String,
    pub to: String,
}

/// The model first names the language of the question and repeats it. Without both, one that has just
/// read mail often answers in another language. Some still do, but notice
/// it once they name the language of the answer, and then translate it in the same response.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct QuestionAnswer {
    /// There if the user wants a list.
    pub filters: Option<ListFilters>,
    pub answer: String,
    pub translated_answer: String,
    pub sources: Vec<String>,
}

impl Answer for QuestionAnswer {
    const SCHEMA: &'static str = r#"{"type":"object","properties":{"questionLanguage":{"type":"string"},"filters":{"anyOf":[{"type":"object","properties":{"after":{"type":"string"},"before":{"type":"string"},"from":{"type":"string"},"hasAttachment":{"type":"boolean"},"isStarred":{"type":"boolean"},"subject":{"type":"string"},"text":{"type":"string"},"to":{"type":"string"}},"required":["after","before","from","hasAttachment","isStarred","subject","text","to"],"additionalProperties":false},{"type":"null"}]},"question":{"type":"string"},"answer":{"type":"string"},"answerLanguage":{"type":"string"},"translatedAnswer":{"type":"string"},"sources":{"type":"array","items":{"type":"string"}}},"required":["questionLanguage","filters","question","answer","answerLanguage","translatedAnswer","sources"],"additionalProperties":false}"#;
}

/// One step of a model that cannot call the tools itself: what to look for next, or the answer.
#[derive(Deserialize)]
pub(crate) struct QuestionStep {
    #[serde(default)]
    pub searches: Vec<MailSearch>,
    #[serde(default)]
    pub reads: Vec<String>,
    #[serde(flatten)]
    pub answer: QuestionAnswer,
}

impl Answer for QuestionStep {
    const SCHEMA: &'static str = r#"{"type":"object","properties":{"questionLanguage":{"type":"string"},"searches":{"type":"array","items":{"type":"object","properties":{"text":{"type":"string"},"from":{"type":"string"},"to":{"type":"string"},"after":{"type":"string"},"before":{"type":"string"}},"additionalProperties":false}},"reads":{"type":"array","items":{"type":"string"}},"filters":{"anyOf":[{"type":"object","properties":{"after":{"type":"string"},"before":{"type":"string"},"from":{"type":"string"},"hasAttachment":{"type":"boolean"},"isStarred":{"type":"boolean"},"subject":{"type":"string"},"text":{"type":"string"},"to":{"type":"string"}},"required":["after","before","from","hasAttachment","isStarred","subject","text","to"],"additionalProperties":false},{"type":"null"}]},"question":{"type":"string"},"answer":{"type":"string"},"answerLanguage":{"type":"string"},"translatedAnswer":{"type":"string"},"sources":{"type":"array","items":{"type":"string"}}},"required":["questionLanguage"],"additionalProperties":false}"#;
}

/// One request as the providers see it.
pub(crate) struct Prompt<'a> {
    pub model: &'a str,
    pub reasoning: Option<&'a str>,
    /// Where the model finds the tools to look at mail with, if it may. Only Codex and Claude Code
    /// can call them.
    pub mailbox: Option<&'a MailServer>,
    /// Fixed text of Kisa's.
    pub system: &'a str,
    /// Holds mail, or what the user searches or asks for.
    pub user: &'a str,
}

pub(crate) async fn generate<A: Answer>(
    providers: &Providers,
    selection: &AiModelSelection,
    system: &str,
    user: &str,
) -> Reply<A> {
    generate_with(providers, selection, None, system, user).await
}

pub(crate) async fn generate_with<A: Answer>(
    providers: &Providers,
    selection: &AiModelSelection,
    mailbox: Option<&MailServer>,
    system: &str,
    user: &str,
) -> Reply<A> {
    let prompt = Prompt {
        mailbox,
        model: &selection.model,
        reasoning: selection.reasoning.as_deref(),
        system,
        user,
    };

    match selection.provider {
        AiProvider::Codex => providers.generate_with_codex(&prompt).await,
        AiProvider::Claude => providers.generate_with_claude(&prompt).await,
        AiProvider::Opencode => providers.generate_with_opencode(&prompt).await,
    }
}

/// Reads an answer. What is wrong with one is not told, since that would quote it.
pub(crate) fn parse_answer<A: Answer>(provider: AiProvider, json: &str) -> Reply<A> {
    serde_json::from_str(json).map_err(|_| {
        UserError::new(format!(
            "{} returned an invalid response",
            provider.as_str()
        ))
    })
}

/// The model a request names, or else the one chosen in Settings.
pub(crate) fn choose_model(
    settings: &AiSettings,
    requested: Option<AiModelSelection>,
) -> Reply<AiModelSelection> {
    if let Some(requested) = requested {
        return Ok(requested);
    }

    let models = &settings.provider_models;
    let reasoning = &settings.provider_reasoning;
    let chosen = settings.active_provider.and_then(|provider| {
        let (model, reasoning) = match provider {
            AiProvider::Codex => (Some(&models.codex), &reasoning.codex),
            AiProvider::Claude => (Some(&models.claude), &reasoning.claude),
            AiProvider::Opencode => (models.opencode.as_ref(), &reasoning.opencode),
        };

        Some(AiModelSelection {
            model: model?.clone(),
            provider,
            reasoning: reasoning.clone(),
        })
    });

    chosen.ok_or_else(|| "Choose an AI model before using AI features".into())
}
