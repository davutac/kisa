//! Writing help. Nothing is asked of a model; the answers are fixed.

use kisa_contracts::{
    AiAnswer, AiAuthentication, AiCleanupRequest, AiEmailRequest, AiModel, AiModelSelection,
    AiProvider, AiProviderStatus, AiQuestion, AiQuestionStep, AiReasoningOption, AiReplyRequest,
    AiSearch, AiSummaryLine, AiThreadSummary, AiWrittenDraft, AiWrittenReply, KisaEvent, LabelId,
    Reply, SearchField, SearchFilter, SearchRequest, ThreadKey, UserError, WritingStyleId,
};
use kisa_text::whitespace::trim;

use super::FakeWorld;

const NO_MODEL: &str = "Choose an AI model before using AI features";
const NOT_CACHED: &str = "This email conversation is not available in the local cache";
const ANSWER: &str = "Jonas asked for two changes: prices on the menu boards one size larger, and the mark lower on the cup sleeves so that a hand does not cover it.";
const REPLY: &str = "Thank you for your message. That works for me.\n\nI will get back to you with the details tomorrow.";
const EMAIL: &str = "<p>Hi Jonas,</p><p>The menu boards are ready, with the prices one size larger as you asked. Could we go over them on Tuesday morning?</p><p>Best regards,</p>";
const SUMMARY: &str =
    "Jonas approved the second round and wants two small changes before the files go to print:";
const SUMMARY_POINTS: [&str; 2] = [
    "Prices on the menu boards one size larger",
    "The mark lower on the cup sleeves, so that a hand does not cover it",
];
const EMAIL_SUBJECT: &str = "Menu boards ready for review";

/// Claude Code's effort levels. The newer models also have the fourth.
const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

fn efforts(ids: &[&str], default: &str) -> Vec<AiReasoningOption> {
    ids.iter()
        .map(|id| AiReasoningOption {
            description: None,
            id: (*id).into(),
            is_default: *id == default,
            label: None,
        })
        .collect()
}

fn model(id: &str, name: &str, is_default: bool, options: Vec<AiReasoningOption>) -> AiModel {
    AiModel {
        id: id.into(),
        is_default,
        name: name.into(),
        option_label: None,
        reasoning_options: options,
    }
}

fn claude_models() -> Vec<AiModel> {
    let without_xhigh = ["low", "medium", "high", "max"];
    let mut models: Vec<_> = [
        ("claude-fable-5-1", "Fable 5.1", &EFFORTS[..], "high"),
        ("claude-fable-5", "Fable 5", &EFFORTS[..], "high"),
        ("claude-opus-5-5", "Opus 5.5", &EFFORTS[..], "medium"),
        ("claude-opus-5", "Opus 5", &EFFORTS[..], "high"),
        ("claude-sonnet-5", "Sonnet 5", &EFFORTS[..], "high"),
        ("claude-opus-4-8", "Opus 4.8", &EFFORTS[..], "high"),
        ("claude-opus-4-7", "Opus 4.7", &EFFORTS[..], "xhigh"),
        ("claude-opus-4-6", "Opus 4.6", &without_xhigh[..], "high"),
        ("claude-opus-4-5", "Opus 4.5", &without_xhigh[..], "high"),
        (
            "claude-sonnet-4-6",
            "Sonnet 4.6",
            &without_xhigh[..],
            "high",
        ),
    ]
    .into_iter()
    .map(|(id, name, ids, default)| model(id, name, id == "claude-sonnet-5", efforts(ids, default)))
    .collect();
    let thinking = |id: &str, label: &str, is_default| AiReasoningOption {
        description: None,
        id: id.into(),
        is_default,
        label: Some(label.into()),
    };
    models.push(AiModel {
        option_label: Some("Thinking".into()),
        ..model(
            "claude-haiku-4-5",
            "Haiku 4.5",
            false,
            vec![
                thinking("disabled", "Off", true),
                thinking("enabled", "On", false),
            ],
        )
    });
    models
}

/// The three tools as the reference captures show them, installed and signed in.
pub(super) fn providers() -> Vec<AiProviderStatus> {
    let status = |provider, version: &str, models| AiProviderStatus {
        auth_email: None,
        auth_label: None,
        authentication: AiAuthentication::Authenticated,
        error: None,
        installed: true,
        message: None,
        models,
        provider,
        version: Some(version.into()),
    };
    let email = Some("someone@redacted.example".to_owned());

    vec![
        AiProviderStatus {
            auth_email: email.clone(),
            auth_label: Some("ChatGPT Pro 5x Subscription".into()),
            ..status(
                AiProvider::Codex,
                "0.179.0",
                vec![model(
                    "gpt-5.6-luna",
                    "GPT-5.6-Luna",
                    true,
                    efforts(&EFFORTS[..4], "low"),
                )],
            )
        },
        AiProviderStatus {
            auth_email: email,
            ..status(AiProvider::Claude, "2.1.355", claude_models())
        },
        AiProviderStatus {
            auth_label: Some("opencode".into()),
            message: Some("4 upstream providers connected through OpenCode.".into()),
            ..status(
                AiProvider::Opencode,
                "2.4.1",
                vec![model(
                    "opencode/sample-model",
                    "Sample model",
                    false,
                    Vec::new(),
                )],
            )
        },
    ]
}

impl FakeWorld {
    /// Refuses when neither the request nor the settings name a model.
    pub(super) fn require_model(&self, requested: Option<&AiModelSelection>) -> Reply<()> {
        let settings = &self.ai_settings;
        let is_chosen = match settings.active_provider {
            None => false,
            Some(AiProvider::Opencode) => settings.provider_models.opencode.is_some(),
            Some(AiProvider::Codex | AiProvider::Claude) => true,
        };

        if requested.is_some() || is_chosen {
            Ok(())
        } else {
            Err(NO_MODEL.into())
        }
    }

    fn style_or_first(&self, chosen: Option<&WritingStyleId>) -> Option<WritingStyleId> {
        chosen
            .or_else(|| self.writing_styles.first().map(|style| &style.id))
            .cloned()
    }

    pub fn generate_reply(&self, request: &AiReplyRequest) -> Reply<AiWrittenReply> {
        self.require_model(request.model.as_ref())?;
        self.conversation(&request.key)
            .map(|_| AiWrittenReply {
                body: REPLY.to_owned(),
                style: self.style_or_first(request.style.as_ref()),
            })
            .ok_or_else(|| NOT_CACHED.into())
    }

    pub fn generate_email(&self, request: &AiEmailRequest) -> Reply<AiWrittenDraft> {
        self.require_model(request.model.as_ref())?;
        let own = trim(&request.subject);

        Ok(AiWrittenDraft {
            body: EMAIL.to_owned(),
            style: self.style_or_first(request.style.as_ref()),
            subject: if own.is_empty() { EMAIL_SUBJECT } else { own }.to_owned(),
        })
    }

    /// Tidies whitespace, which is enough to see a draft change.
    pub fn cleanup_draft(&self, request: &AiCleanupRequest) -> Reply<AiWrittenDraft> {
        self.require_model(request.model.as_ref())?;
        let body: Vec<_> = request.body.lines().map(trim).collect();

        Ok(AiWrittenDraft {
            body: trim(&body.join("\n")).to_owned(),
            style: None,
            subject: trim(trim(&request.subject).lines().next().unwrap_or_default()).to_owned(),
        })
    }

    /// The sample's questions are about one person. One without a question mark asks for a list,
    /// another is answered from the newest conversation.
    pub fn ask_mailbox(&mut self, question: &AiQuestion) -> Reply<AiAnswer> {
        self.require_model(question.model.as_ref())?;
        if !self.ai_settings.may_read_mailbox {
            return Err("Allow AI to read your mail in Settings to ask about it".into());
        }
        let filter = |field, value: &str| SearchFilter {
            field,
            value: value.to_owned(),
        };
        let from = filter(SearchField::From, "Jonas");
        if !question.question.contains('?') {
            return Ok(AiAnswer::List(AiSearch {
                filters: vec![from, filter(SearchField::After, "2026-01-01")],
                text: String::new(),
            }));
        }
        let mut filters = question.filters.clone();
        filters.push(from);
        let found = self.search(&SearchRequest {
            account_ids: question.account_ids.clone(),
            except_trash: true,
            filters,
            limit: Some(2),
            ..SearchRequest::default()
        })?;
        self.emit(KisaEvent::AiQuestionProgress {
            id: question.id,
            step: AiQuestionStep::Searching,
        });

        Ok(AiAnswer::Text {
            text: if found.threads.is_empty() {
                "I did not find that in your mail.".to_owned()
            } else {
                ANSWER.to_owned()
            },
            sources: found.threads,
        })
    }

    pub fn summarize(&self, key: &ThreadKey) -> Reply<AiThreadSummary> {
        self.require_model(None)?;
        if self.conversation(key).is_none() {
            return Err(NOT_CACHED.into());
        }
        let points = SUMMARY_POINTS.map(|point| AiSummaryLine::Point(point.to_owned()));
        let mut lines = vec![AiSummaryLine::Paragraph(SUMMARY.to_owned())];
        lines.extend(points);
        Ok(AiThreadSummary {
            is_partial: false,
            lines,
        })
    }

    /// Applies the first of the account's labels that the conversation lacks.
    pub fn categorize(&mut self, key: &ThreadKey) -> Reply<Vec<LabelId>> {
        self.require_model(None)?;
        let conversation = self
            .conversation(key)
            .ok_or_else(|| UserError::from(NOT_CACHED))?;
        let missing = self
            .labels
            .iter()
            .filter(|label| label.account_id == key.account_id)
            .map(super::labels::UserLabel::id)
            .find(|label| !conversation.labels().contains(label));
        let Some(label_id) = missing else {
            return Ok(Vec::new());
        };
        self.act_on_thread(
            key,
            &kisa_contracts::BulkOperation::SetLabel {
                applied: true,
                label_id: label_id.clone(),
            },
        )?;

        Ok(vec![label_id])
    }
}
