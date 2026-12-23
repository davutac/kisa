//! Codex: `codex exec` writes, `codex app-server` tells about sign-in and models.

use std::fs;

use kisa_contracts::{
    AiAuthentication, AiModel, AiProvider, AiProviderStatus, AiReasoningOption, Reply,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::time::timeout;

use super::{
    GENERATION_TIMEOUT, PROBE_TIMEOUT, Providers, not_installed, parse_version, temporary_folder,
};
use crate::generation::{Answer, Prompt, parse_answer};
use crate::process::{Conversation, ToolCommand};

const MAX_LINE_BYTES: usize = 1024 * 1024;

impl Providers {
    pub(crate) async fn generate_with_codex<A: Answer>(&self, prompt: &Prompt<'_>) -> Reply<A> {
        const NOT_PREPARED: &str = "Could not prepare the AI request";

        let folder = temporary_folder()?;
        let output_file = folder.path().join("output.json");
        let schema_file = folder.path().join("schema.json");
        fs::write(&schema_file, A::SCHEMA).map_err(|_| NOT_PREPARED)?;

        let reasoning = prompt
            .reasoning
            .map(|effort| format!("model_reasoning_effort={}", Value::from(effort)));
        let mut args = vec![
            "exec",
            "--ephemeral",
            "--skip-git-repo-check",
            "--sandbox",
            "read-only",
            "--model",
            prompt.model,
        ];
        if let Some(reasoning) = &reasoning {
            args.extend(["--config", reasoning]);
        }
        args.extend([
            "--output-schema",
            schema_file.to_str().ok_or(NOT_PREPARED)?,
            "--output-last-message",
            output_file.to_str().ok_or(NOT_PREPARED)?,
            "--color",
            "never",
            "-",
        ]);
        // Codex has no option for a system prompt here.
        let input = format!(
            "SYSTEM INSTRUCTIONS\n\n{}\n\nWRITING TASK\n\n{}",
            prompt.system, prompt.user
        );

        let output = self
            .tools
            .run(
                ToolCommand::new("codex", args, GENERATION_TIMEOUT)
                    .inside(&folder)
                    .input(&input),
            )
            .await
            .map_err(|error| self.command_failure(AiProvider::Codex, error))?;

        if output.exit_code != 0 {
            self.diagnostics
                .command_exited("Codex generation", output.exit_code, &output.stderr);
            return Err(
                "Codex could not generate email text. Check its login and model settings".into(),
            );
        }

        let answer =
            fs::read_to_string(&output_file).map_err(|_| "Codex returned no email text")?;
        parse_answer(AiProvider::Codex, &answer)
    }

    pub(super) async fn codex_status(&self) -> AiProviderStatus {
        timeout(PROBE_TIMEOUT, self.ask_codex())
            .await
            .ok()
            .flatten()
            .unwrap_or_else(|| {
                not_installed(
                    AiProvider::Codex,
                    "Codex CLI is not installed or could not be started",
                )
            })
    }

    async fn ask_codex(&self) -> Option<AiProviderStatus> {
        let command = ToolCommand::new("codex", ["app-server"], PROBE_TIMEOUT);
        let mut server = AppServer {
            conversation: self.tools.converse(command, MAX_LINE_BYTES).await.ok()?,
            next_id: 1,
        };

        let initialized = server
            .request(
                "initialize",
                json!({
                    "capabilities": { "experimentalApi": true },
                    "clientInfo": {
                        "name": "kisa_desktop",
                        "title": "Kisa Desktop",
                        "version": self.app_version,
                    },
                }),
            )
            .await?;
        let version = initialized
            .get("userAgent")
            .and_then(Value::as_str)
            .and_then(parse_version);
        server
            .conversation
            .send(&json!({ "method": "initialized" }))
            .await?;

        let AccountAnswer {
            account,
            requires_openai_auth,
        } = parse(server.request("account/read", json!({})).await?)?;
        let status = AiProviderStatus {
            auth_email: None,
            auth_label: account.as_ref().map(|account| account.label().to_owned()),
            authentication: match &account {
                Some(_) => AiAuthentication::Authenticated,
                None if requires_openai_auth => AiAuthentication::Unauthenticated,
                None => AiAuthentication::Unknown,
            },
            error: None,
            installed: true,
            message: None,
            models: Vec::new(),
            provider: AiProvider::Codex,
            version,
        };

        if status.authentication == AiAuthentication::Unauthenticated {
            return Some(status);
        }

        let models = server.models().await?;
        // Neither an account nor a model: whatever answered is of no use.
        if status.authentication == AiAuthentication::Unknown && models.is_empty() {
            return None;
        }

        Some(AiProviderStatus {
            auth_email: match account {
                Some(Account::Chatgpt { email, .. }) => email.filter(|email| !email.is_empty()),
                _ => None,
            },
            models,
            ..status
        })
    }
}

struct AppServer {
    conversation: Conversation,
    next_id: i64,
}

impl AppServer {
    /// `None` when the server refuses, stops or is not understood.
    async fn request(&mut self, method: &str, params: Value) -> Option<Value> {
        let id = self.next_id;
        self.next_id += 1;
        self.conversation
            .send(&json!({ "id": id, "method": method, "params": params }))
            .await?;

        loop {
            // Notifications and the server's own requests are in between.
            let mut message = self.conversation.receive().await?;
            if message.get("id").and_then(Value::as_i64) != Some(id) {
                continue;
            }
            if let Some(result) = message
                .get_mut("result")
                .filter(|result| result.is_object())
            {
                return Some(result.take());
            }
            if message.get("error").is_some_and(Value::is_object) {
                return None;
            }
        }
    }

    /// Every page of the models Codex shows to a person.
    async fn models(&mut self) -> Option<Vec<AiModel>> {
        let mut models = Vec::new();
        let mut params = json!({});

        loop {
            let page: ModelPage = parse(self.request("model/list", params).await?)?;

            for model in page.data {
                let has_empty_id = model.model.is_empty()
                    || model
                        .supported_reasoning_efforts
                        .iter()
                        .any(|effort| effort.reasoning_effort.is_empty());
                if has_empty_id {
                    return None;
                }
                if !model.hidden {
                    models.push(model.into());
                }
            }

            match page.next_cursor.filter(|cursor| !cursor.is_empty()) {
                Some(cursor) => params = json!({ "cursor": cursor }),
                None => return Some(models),
            }
        }
    }
}

fn parse<T: DeserializeOwned>(answer: Value) -> Option<T> {
    serde_json::from_value(answer).ok()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AccountAnswer {
    account: Option<Account>,
    requires_openai_auth: bool,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum Account {
    ApiKey,
    AmazonBedrock,
    #[serde(rename_all = "camelCase")]
    Chatgpt {
        email: Option<String>,
        plan_type: String,
    },
}

impl Account {
    fn label(&self) -> &'static str {
        let plan = match self {
            Self::ApiKey => return "OpenAI API Key",
            Self::AmazonBedrock => return "Amazon Bedrock",
            Self::Chatgpt { plan_type, .. } => plan_type,
        };

        match plan.as_str() {
            "business" | "self_serve_business_prolite" | "self_serve_business_usage_based" => {
                "ChatGPT Business Subscription"
            }
            "edu" | "edu_plus" | "edu_pro" => "ChatGPT Edu Subscription",
            "ent26" | "enterprise" | "enterprise_cbp_automation" | "enterprise_cbp_usage_based" => {
                "ChatGPT Enterprise Subscription"
            }
            "free" => "ChatGPT Free Subscription",
            "go" => "ChatGPT Go Subscription",
            "plus" => "ChatGPT Plus Subscription",
            "pro" => "ChatGPT Pro 20x Subscription",
            "prolite" => "ChatGPT Pro 5x Subscription",
            "team" => "ChatGPT Team Subscription",
            _ => "ChatGPT Subscription",
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModelPage {
    data: Vec<Model>,
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Model {
    default_reasoning_effort: Option<String>,
    display_name: String,
    hidden: bool,
    is_default: bool,
    model: String,
    #[serde(default)]
    supported_reasoning_efforts: Vec<ReasoningEffort>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReasoningEffort {
    description: String,
    reasoning_effort: String,
}

impl From<Model> for AiModel {
    fn from(model: Model) -> Self {
        Self {
            id: model.model,
            is_default: model.is_default,
            name: model.display_name,
            option_label: None,
            reasoning_options: model
                .supported_reasoning_efforts
                .into_iter()
                .map(|effort| AiReasoningOption {
                    is_default: model.default_reasoning_effort.as_deref()
                        == Some(effort.reasoning_effort.as_str()),
                    description: Some(effort.description),
                    id: effort.reasoning_effort,
                    label: None,
                })
                .collect(),
        }
    }
}
