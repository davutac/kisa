//! What Kisa finds out about each tool.

use kisa_contracts::{AiAuthentication, AiProviderStatus};
use serde_json::{Value, json};

use crate::support::host::FakeHost;
use crate::support::opencode::OpenCode;
use crate::support::toolbox::Toolbox;
use crate::support::{recorded, service};

/// Answers each request as Codex does, with two pages of models.
const CODEX_SERVER: &str = r#"
while read -r line; do
  printf '%s\n' "$line" >> "$me.stdin"
  case "$line" in
    *'"initialize"'*) echo 'not json'; echo '{"id":1,"result":{"userAgent":"kisa_desktop/0.147.0 (Mac)"}}' ;;
    *account/read*) echo '{"method":"note"}'; echo '{"id":2,"result":{"account":{"type":"chatgpt","email":"p@example.com","planType":"prolite"},"requiresOpenaiAuth":true}}' ;;
    *cursor*) echo '{"id":4,"result":{"data":[{"displayName":"Hidden","hidden":true,"isDefault":false,"model":"h"}],"nextCursor":null}}' ;;
    *model/list*) echo '{"id":3,"result":{"data":[{"displayName":"Luna","hidden":false,"isDefault":true,"model":"gpt-5.6-luna","defaultReasoningEffort":"medium","supportedReasoningEfforts":[{"description":"Fast","reasoningEffort":"low"},{"description":"Mid","reasoningEffort":"medium"}]}],"nextCursor":"c2"}}' ;;
  esac
done
"#;

const CLAUDE_SESSION: &str = r#"
if [ "$1" = --version ]; then echo '2.1.260 (Claude Code)'; exit; fi
read -r line
printf '%s\n' "$line" >> "$me.stdin"
echo '{"type":"system"}'
echo '{"type":"control_response","response":{"subtype":"success","request_id":"1","response":{"account":{"email":"p@example.com","subscriptionType":"Claude Max 5x Subscription"},"models":[{"value":"default","displayName":"Default"},{"value":"opus","resolvedModel":"claude-opus-5-5[1m]","displayName":"Opus"},{"value":"claude-nova-1","displayName":"Nova 1","supportsEffort":true,"supportedEffortLevels":["low","xhigh"]}]}}}'
read -r line && printf '%s\n' "$line" >> "$me.stdin"
"#;

async fn statuses(toolbox: &Toolbox) -> [AiProviderStatus; 3] {
    let service = service(toolbox, &FakeHost::new());
    let statuses = service.list_providers().await.expect("statuses");
    service.stop().await;
    statuses.try_into().expect("three providers")
}

fn lines(toolbox: &Toolbox, file: &str) -> Value {
    let written = toolbox.read(file).expect("it was talked to");
    written
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).expect("JSON"))
        .collect()
}

#[tokio::test]
async fn codex_and_claude_are_asked_as_by_the_typescript_app() {
    let toolbox = Toolbox::new();
    toolbox.install("codex", CODEX_SERVER);
    toolbox.install("claude", CLAUDE_SESSION);

    let [codex, claude, opencode] = statuses(&toolbox).await;

    let recorded = recorded();
    assert_eq!(
        json!(toolbox.args("codex")),
        recorded["codex_probe"]["args"]
    );
    assert_eq!(
        lines(&toolbox, "codex.stdin"),
        recorded["codex_probe"]["stdin"]
    );
    assert_eq!(
        json!(toolbox.args("claude")),
        recorded["claude_probe"]["args"]
    );
    // Nothing follows, so no model is asked anything.
    assert_eq!(
        lines(&toolbox, "claude.stdin"),
        recorded["claude_probe"]["stdin"]
    );
    let variables = toolbox.read("claude.env").expect("it ran");
    assert!(variables.contains("ENABLE_CLAUDEAI_MCP_SERVERS=false\n"));
    assert!(!variables.contains("\nDEBUG="));

    assert_eq!(codex.authentication, AiAuthentication::Authenticated);
    assert_eq!(
        codex.auth_label.as_deref(),
        Some("ChatGPT Pro 5x Subscription")
    );
    assert_eq!(codex.auth_email.as_deref(), Some("p@example.com"));
    assert_eq!(codex.version.as_deref(), Some("0.147.0"));
    assert_eq!(codex.models.len(), 1);
    assert!(codex.models[0].reasoning_options[1].is_default);

    assert_eq!(
        claude.auth_label.as_deref(),
        Some("Claude Max 5x Subscription")
    );
    assert_eq!(
        claude.message.as_deref(),
        Some("Upgrade Claude Code to v2.1.280 or newer to access Opus 5.5.")
    );
    let models: Vec<&str> = claude
        .models
        .iter()
        .map(|model| model.id.as_str())
        .collect();
    assert_eq!(models.len(), 11);
    assert!(!models.contains(&"claude-opus-5-5"));
    assert_eq!(models.last(), Some(&"claude-nova-1"));

    assert!(!opencode.installed);
    assert_eq!(
        opencode.error.as_deref(),
        Some("OpenCode CLI is not installed or could not be started")
    );
}

#[tokio::test]
async fn opencode_models_come_from_an_empty_folder_that_is_forgotten_again() {
    let toolbox = Toolbox::new();
    let server = OpenCode::start(&toolbox, 200, Value::Null).await;
    let service = service(&toolbox, &FakeHost::new());

    let [_, _, opencode] = <[_; 3]>::try_from(service.list_providers().await.expect("statuses"))
        .expect("three providers");

    assert_eq!(opencode.authentication, AiAuthentication::Authenticated);
    assert_eq!(
        opencode.message.as_deref(),
        Some("1 upstream provider connected through OpenCode.")
    );
    assert_eq!(opencode.models.len(), 1);
    assert_eq!(opencode.models[0].id, "openai/gpt-5");
    assert!(opencode.models[0].reasoning_options[1].is_default);

    server.wait_until_evicted().await;
    let requests = server.requests();
    let targets: Vec<&str> = requests
        .iter()
        .map(|request| request.target.as_str())
        .collect();
    assert_eq!(
        targets[..3],
        ["GET /api/info", "GET /api/event", "GET /api/location"]
    );
    assert_eq!(targets.last(), Some(&"DELETE /api/debug/location"));
    let query = &requests[2].query;
    assert!(query.starts_with("location%5Bdirectory%5D=%2F") && query.contains("kisa-ai-"));
    assert!(requests[3..].iter().all(|request| request.query == *query));
    service.stop().await;
}
