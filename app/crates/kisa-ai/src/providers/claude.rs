//! Claude Code: `claude --print` writes, and a session that is never sent a message tells about
//! sign-in and models.

use kisa_contracts::{AiAuthentication, AiProvider, AiProviderStatus, Reply};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::timeout;

use super::claude_models::{
    ReportedModel, additional_models, known_models, reasoning_args, upgrade_message,
};
use super::{
    GENERATION_TIMEOUT, PROBE_TIMEOUT, Providers, mailbox_variables, not_installed,
    temporary_folder,
};
use crate::generation::{Answer, Prompt};
use crate::mail_server::{READ, SEARCH, SERVER, TOKEN_VARIABLE};
use crate::process::ToolCommand;

/// Without it Claude Code also sends the prompt to a second model, to name a session that nobody keeps,
/// and ends only once its telemetry is out.
const QUIET: (&str, &str) = ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1");

/// The answer to `initialize` describes every command and agent the user has, on one line.
const MAX_LINE_BYTES: usize = 8 * 1024 * 1024;

impl Providers {
    /// Claude Code's own tools are off, and so are the user's MCP servers, hooks and instructions.
    /// Only Kisa's fixed text is on the command line; mail is on standard input.
    pub(crate) async fn generate_with_claude<A: Answer>(&self, prompt: &Prompt<'_>) -> Reply<A> {
        const INVALID: &str = "Claude returned an invalid response";

        let folder = temporary_folder()?;
        let reasoning = reasoning_args(prompt.reasoning, prompt.model);
        let mut args = vec![
            "--print",
            "--output-format",
            "json",
            "--json-schema",
            A::SCHEMA,
            "--model",
            prompt.model,
        ];
        args.extend(reasoning.iter().map(String::as_str));
        args.extend(["--no-session-persistence", "--no-chrome"]);
        let servers = prompt.mailbox.map(|server| mcp_servers(&server.url));
        let allowed = format!("mcp__{SERVER}__{SEARCH},mcp__{SERVER}__{READ}");
        match &servers {
            None => args.extend([
                "--safe-mode",
                "--strict-mcp-config",
                "--mcp-config",
                // Claude Code refuses a bare `{}`.
                r#"{"mcpServers":{}}"#,
                "--tools",
                "",
                "--permission-mode",
                "plan",
            ]),
            // Safe mode would leave Kisa's own server out too, so here each kind of customization is
            // turned off by itself.
            Some(servers) => args.extend([
                "--restricted",
                "--setting-sources",
                "",
                "--disable-slash-commands",
                "--strict-mcp-config",
                "--mcp-config",
                servers,
                "--tools",
                "",
                "--allowedTools",
                &allowed,
                "--permission-mode",
                "dontAsk",
            ]),
        }
        args.extend(["--system-prompt", prompt.system]);
        let direct = self.without_proxy().await;
        let mut variables = mailbox_variables(prompt.mailbox, &direct);
        variables.push(QUIET);

        let output = self
            .tools
            .run(
                ToolCommand::new("claude", args, GENERATION_TIMEOUT)
                    .inside(&folder)
                    .variables(&variables, &[])
                    .input(prompt.user),
            )
            .await
            .map_err(|error| self.command_failure(AiProvider::Claude, error))?;

        if output.exit_code != 0 {
            self.diagnostics
                .command_exited("Claude generation", output.exit_code, &output.stderr);
            return Err(if output.stderr.contains("unknown option") {
                "This version of Claude Code is too old. Update Claude Code and try again".into()
            } else {
                "Claude could not answer. Check its login and model settings".into()
            });
        }

        let envelope: Envelope<A> = serde_json::from_str(&output.stdout).map_err(|_| INVALID)?;
        Ok(envelope.structured_output)
    }

    pub(super) async fn claude_status(&self) -> AiProviderStatus {
        let Some(version) = self.version_of("claude").await else {
            return not_installed(
                AiProvider::Claude,
                "Claude Code CLI is not installed or could not be started",
            );
        };
        let session = timeout(PROBE_TIMEOUT, self.ask_claude())
            .await
            .ok()
            .flatten()
            .unwrap_or_default();

        let mut models = known_models(version.as_deref());
        models.extend(additional_models(session.models));

        AiProviderStatus {
            auth_label: session.account.as_ref().and_then(Account::label),
            authentication: match session.account {
                Some(_) => AiAuthentication::Authenticated,
                None => AiAuthentication::Unknown,
            },
            auth_email: session.account.and_then(|account| account.email),
            error: None,
            installed: true,
            message: upgrade_message(version.as_deref()),
            models,
            provider: AiProvider::Claude,
            version,
        }
    }

    /// Opens a session as Anthropic's Agent SDK does and reads what it is told at the start. No
    /// message is ever sent, so no model is asked anything.
    async fn ask_claude(&self) -> Option<Session> {
        let command = ToolCommand::new(
            "claude",
            [
                "--output-format",
                "stream-json",
                "--verbose",
                "--input-format",
                "stream-json",
                "--setting-sources=user,project,local",
                "--strict-mcp-config",
                "--no-session-persistence",
            ],
            PROBE_TIMEOUT,
        )
        .variables(
            &[
                ("BUN_ENABLE_CRASH_REPORTING", "0"),
                ("ENABLE_CLAUDEAI_MCP_SERVERS", "false"),
            ],
            &["DEBUG", "NODE_OPTIONS"],
        );
        let mut conversation = self.tools.converse(command, MAX_LINE_BYTES).await.ok()?;

        conversation
            .send(&json!({
                "type": "control_request",
                "request_id": "1",
                "request": { "subtype": "initialize", "systemPrompt": [""] },
            }))
            .await?;

        loop {
            let mut message = conversation.receive().await?;
            if message["type"] != "control_response" || message["response"]["request_id"] != "1" {
                continue;
            }
            if message["response"]["subtype"] != "success" {
                return None;
            }

            let session = &mut message["response"]["response"];
            return Some(Session {
                account: serde_json::from_value(session["account"].take()).ok()?,
                models: match session["models"].take() {
                    Value::Array(rows) => rows
                        .into_iter()
                        .filter_map(|row| serde_json::from_value(row).ok())
                        .collect(),
                    _ => Vec::new(),
                },
            });
        }
    }
}

/// Claude Code puts the token in itself, from its variables.
fn mcp_servers(url: &str) -> String {
    let server = json!({
        "type": "http",
        "url": url,
        "headers": { "Authorization": format!("Bearer ${{{TOKEN_VARIABLE}}}") },
    });
    json!({ "mcpServers": { SERVER: server } }).to_string()
}

#[derive(Deserialize)]
struct Envelope<A> {
    structured_output: A,
}

#[derive(Default)]
struct Session {
    account: Option<Account>,
    models: Vec<ReportedModel>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Account {
    api_provider: Option<String>,
    email: Option<String>,
    subscription_type: Option<String>,
    token_source: Option<String>,
}

impl Account {
    fn label(&self) -> Option<String> {
        let token_source = self.token_source.as_deref().map(squeeze);
        if let Some("apikey" | "anthropicapikey" | "anthropicauthtoken") = token_source.as_deref() {
            return Some("Claude API Key".into());
        }
        if self.api_provider.as_deref() == Some("bedrock") {
            return Some("Amazon Bedrock".into());
        }

        let plan = match squeeze(self.subscription_type.as_deref()?).as_str() {
            "enterprise" | "claudeenterprisesubscription" => "Enterprise",
            "free" | "claudefreesubscription" => "Free",
            "max" | "claudemaxsubscription" => "Max",
            "max20" | "claudemax20xsubscription" => "Max 20x",
            "max5" | "claudemax5xsubscription" => "Max 5x",
            "pro" | "claudeprosubscription" => "Pro",
            "team" | "claudeteamsubscription" => "Team",
            _ => return None,
        };
        Some(format!("Claude {plan} Subscription"))
    }
}

/// Lower case, without spaces, dashes and underscores.
fn squeeze(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter(|character| {
            !matches!(character, '_' | '-') && !kisa_text::whitespace::is_space(*character)
        })
        .collect()
}
