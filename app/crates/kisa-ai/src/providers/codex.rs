//! Codex: `codex exec` writes, `codex app-server` tells about sign-in, models and settings.

use std::fs;

use kisa_contracts::{
    AiAuthentication, AiModel, AiProvider, AiProviderStatus, AiReasoningOption, Reply,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use tokio::time::timeout;

use super::{
    GENERATION_TIMEOUT, PROBE_TIMEOUT, Providers, mailbox_variables, not_installed, parse_version,
    temporary_folder,
};
use crate::generation::{Answer, Prompt, parse_answer};
use crate::mail_server::{READ, SEARCH, SERVER, TOKEN_VARIABLE};
use crate::process::{Conversation, ToolCommand, ToolError};

const MAX_LINE_BYTES: usize = 1024 * 1024;

/// What a model that reads mail must not have. The user's settings, with their MCP servers, are left
/// out as a whole; these are on without any. Codex skips the names it does not know.
const WITHOUT_TOOLS: [&str; 7] = [
    r#"web_search="disabled""#,
    "features.shell_tool=false",
    "features.apps=false",
    "features.plugins=false",
    "features.view_image=false",
    "features.image_generation=false",
    "features.goals=false",
];

/// For a question Kisa's instructions take the place of Codex's own. Those are about writing code, are
/// sent again with every call of a tool, and have the model comment on each of them. The rest is what
/// Codex adds about the computer, such as its time zone.
const WITHOUT_CONTEXT: [&str; 2] = [
    "include_permissions_instructions=false",
    "include_environment_context=false",
];

/// How `codex` ends when it does not know an option.
const UNKNOWN_OPTION: i32 = 2;

impl Providers {
    /// Mail is on standard input. The user's own settings are not loaded, because they can give the
    /// model tools that reach their accounts; only the [`Route`] is taken from them.
    pub(crate) async fn generate_with_codex<A: Answer>(&self, prompt: &Prompt<'_>) -> Reply<A> {
        const NOT_PREPARED: &str = "Could not prepare the AI request";

        let route = self.codex_route().await?;
        let folder = temporary_folder()?;
        let output_file = folder.path().join("output.json");
        let schema_file = folder.path().join("schema.json");
        fs::write(&schema_file, A::SCHEMA).map_err(|_| NOT_PREPARED)?;

        let reasoning = prompt
            .reasoning
            .map(|effort| format!("model_reasoning_effort={}", Value::from(effort)));
        let mut args = vec![
            "exec",
            "--ignore-user-config",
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
        for setting in WITHOUT_TOOLS
            .into_iter()
            .chain(route.iter().map(String::as_str))
        {
            args.extend(["--config", setting]);
        }
        let server = prompt.mailbox.map(|server| {
            format!(
                "mcp_servers.{SERVER}={{url={},bearer_token_env_var=\"{TOKEN_VARIABLE}\",\
                 enabled_tools=[\"{SEARCH}\",\"{READ}\"],default_tools_approval_mode=\"approve\"}}",
                Value::from(server.url.as_str())
            )
        });
        let instructions_file = folder.path().join("instructions.md");
        let instructions = format!(
            "model_instructions_file={}",
            Value::from(instructions_file.to_str().ok_or(NOT_PREPARED)?)
        );
        if let Some(server) = &server {
            fs::write(&instructions_file, prompt.system).map_err(|_| NOT_PREPARED)?;
            args.extend(["--config", server, "--config", &instructions]);
            for setting in WITHOUT_CONTEXT {
                args.extend(["--config", setting]);
            }
        }
        let direct = self.without_proxy().await;
        let variables = mailbox_variables(prompt.mailbox, &direct);
        args.extend([
            "--output-schema",
            schema_file.to_str().ok_or(NOT_PREPARED)?,
            "--output-last-message",
            output_file.to_str().ok_or(NOT_PREPARED)?,
            "--color",
            "never",
            "-",
        ]);
        let input = match prompt.mailbox {
            Some(_) => prompt.user.to_owned(),
            None => format!(
                "SYSTEM INSTRUCTIONS\n\n{}\n\nWRITING TASK\n\n{}",
                prompt.system, prompt.user
            ),
        };

        let output = self
            .tools
            .run(
                ToolCommand::new("codex", args, GENERATION_TIMEOUT)
                    .inside(&folder)
                    .variables(&variables, &[])
                    .input(&input),
            )
            .await
            .map_err(|error| self.command_failure(AiProvider::Codex, error))?;

        if output.exit_code != 0 {
            self.diagnostics
                .command_exited("Codex generation", output.exit_code, &output.stderr);
            return Err(if output.exit_code == UNKNOWN_OPTION {
                "This version of Codex is too old. Update Codex and try again".into()
            } else {
                "Codex could not answer. Check its login and model settings".into()
            });
        }

        let answer = fs::read_to_string(&output_file).map_err(|_| "Codex returned no answer")?;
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

    /// The user's own route, as `--config` values. Without it a prompt meant for a company's or a
    /// local model would go to OpenAI, so when it cannot be told nothing is sent.
    async fn codex_route(&self) -> Reply<Vec<String>> {
        const UNREADABLE: &str = "Could not read Codex's settings. Update Codex and try again";

        let ask = async {
            let mut server = self.codex_server().await?;
            let Some(_) = server.initialize(&self.app_version).await else {
                return Ok(None);
            };
            Ok(server.request("config/read", json!({})).await)
        };
        let settings = timeout(PROBE_TIMEOUT, ask)
            .await
            .unwrap_or(Err(ToolError::TimedOut))
            .map_err(|error| self.command_failure(AiProvider::Codex, error))?;

        let SettingsAnswer { config } = settings.and_then(parse).ok_or(UNREADABLE)?;
        config.settings()
    }

    async fn codex_server(&self) -> Result<AppServer, ToolError> {
        let command = ToolCommand::new("codex", ["app-server"], PROBE_TIMEOUT);

        Ok(AppServer {
            conversation: self.tools.converse(command, MAX_LINE_BYTES).await?,
            next_id: 1,
        })
    }

    async fn ask_codex(&self) -> Option<AiProviderStatus> {
        let mut server = self.codex_server().await.ok()?;
        let version = server
            .initialize(&self.app_version)
            .await?
            .get("userAgent")
            .and_then(Value::as_str)
            .and_then(parse_version);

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
    /// What every conversation starts with. Answers what the server says of itself.
    async fn initialize(&mut self, app_version: &str) -> Option<Value> {
        let initialized = self
            .request(
                "initialize",
                json!({
                    "capabilities": { "experimentalApi": true },
                    "clientInfo": {
                        "name": "kisa_desktop",
                        "title": "Kisa Desktop",
                        "version": app_version,
                    },
                }),
            )
            .await?;
        self.conversation
            .send(&json!({ "method": "initialized" }))
            .await?;
        Some(initialized)
    }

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
struct SettingsAnswer {
    config: Route,
}

/// Which model service Codex talks to, and where its sign-in for it is kept. It may hold a key, so
/// there is no `Debug`.
#[derive(Deserialize)]
struct Route {
    chatgpt_base_url: Option<String>,
    cli_auth_credentials_store: Option<String>,
    model_provider: Option<String>,
    model_providers: Option<Map<String, Value>>,
    openai_base_url: Option<String>,
}

impl Route {
    /// Settings of a service that hold keys as they are. Any program can read a command line.
    const SECRETS: [&str; 3] = ["experimental_bearer_token", "http_headers", "query_params"];

    fn settings(self) -> Reply<Vec<String>> {
        let service = self
            .model_provider
            .as_ref()
            .and_then(|id| Some((id.clone(), self.model_providers?.remove(id)?)));
        if let Some((_, service)) = &service
            && Self::SECRETS.iter().any(|name| !service[name].is_null())
        {
            return Err("Codex keeps a key for its model provider in its settings file, and Kisa cannot pass it on safely. Name an environment variable for it there instead".into());
        }
        let services = service.map(|(id, service)| json!({ id: service }));

        Ok([
            ("chatgpt_base_url", self.chatgpt_base_url.map(Value::from)),
            (
                "cli_auth_credentials_store",
                self.cli_auth_credentials_store.map(Value::from),
            ),
            ("model_provider", self.model_provider.map(Value::from)),
            ("model_providers", services),
            ("openai_base_url", self.openai_base_url.map(Value::from)),
        ]
        .into_iter()
        .filter_map(|(name, value)| Some(format!("{name}={}", to_toml(&value?))))
        .collect())
    }
}

/// On one line. TOML has no null, so what is null is left out.
fn to_toml(value: &Value) -> String {
    match value {
        Value::Object(fields) => {
            let fields: Vec<String> = fields
                .iter()
                .filter(|(_, value)| !value.is_null())
                .map(|(name, value)| format!("{}={}", Value::from(name.as_str()), to_toml(value)))
                .collect();
            format!("{{{}}}", fields.join(","))
        }
        Value::Array(items) => {
            let items: Vec<String> = items.iter().map(to_toml).collect();
            format!("[{}]", items.join(","))
        }
        value => value.to_string(),
    }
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
