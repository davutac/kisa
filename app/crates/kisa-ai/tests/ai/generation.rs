//! What a tool is started with and told, compared with the TypeScript app.

use std::path::Path;

use kisa_contracts::{AiCleanupRequest, AiProvider, AiReplyRequest};
use regex::Regex;
use serde_json::{Value, json};

use crate::support::host::FakeHost;
use crate::support::opencode::OpenCode;
use crate::support::toolbox::{CLAUDE_WRITES, CODEX_WRITES, Toolbox};
use crate::support::{model, recorded, service, thread};

const BODY: &str = r#"{"body":" <p>Yes {x}</p>\n"}"#;
const CLEANED: &str = r#"{"body":"<p>Clean</p>","subject":" Clean\nBcc: eve@example.com"}"#;
const LABELS: &str = r#"{"labelIds":[]}"#;

/// What Kisa tells Codex beyond what the TypeScript app did, which let a model that reads mail use
/// the MCP servers and connected accounts of the user's own Codex.
const WITHOUT_TOOLS: [&str; 7] = [
    r#"web_search="disabled""#,
    "features.shell_tool=false",
    "features.apps=false",
    "features.plugins=false",
    "features.view_image=false",
    "features.image_generation=false",
    "features.goals=false",
];

/// The recorded arguments with those added.
fn without_tools(recorded: &Value) -> Value {
    let mut args: Vec<&str> = recorded
        .as_array()
        .expect("a list")
        .iter()
        .map(text)
        .collect();
    let settings = args.iter().position(|arg| *arg == "--output-schema");
    let at = settings.expect("Codex is given a schema");
    args.splice(
        at..at,
        WITHOUT_TOOLS
            .into_iter()
            .flat_map(|setting| ["--config", setting]),
    );
    args.insert(1, "--ignore-user-config");
    json!(args)
}

/// The recorded arguments with the one that keeps the user's browser out.
fn without_browser(recorded: &Value) -> Value {
    let mut args = recorded.as_array().expect("a list").clone();
    let safe = args.iter().position(|arg| arg == "--safe-mode");
    args.insert(
        safe.expect("Claude Code is in safe mode"),
        json!("--no-chrome"),
    );
    json!(args)
}

/// Runs one operation with the conversation, instructions and draft of the recording.
async fn run(toolbox: &Toolbox, operation: &str, recorded: &Value) {
    let provider = AiProvider::parse(text(&recorded["provider"])).expect("a provider");
    let selection = model(
        provider,
        text(&recorded["model"]),
        recorded["reasoning"].as_str(),
    );

    let mut host = FakeHost::new();
    if operation == "categorize" {
        // Categorizing has no choice of its own and takes the settings'.
        let settings = &mut std::sync::Arc::get_mut(&mut host)
            .expect("not shared yet")
            .settings;
        settings.active_provider = Some(provider);
        settings.provider_models.codex.clone_from(&selection.model);
        settings.provider_models.claude.clone_from(&selection.model);
        settings.provider_models.opencode = Some(selection.model.clone());
        settings
            .provider_reasoning
            .codex
            .clone_from(&selection.reasoning);
        settings
            .provider_reasoning
            .claude
            .clone_from(&selection.reasoning);
        settings
            .provider_reasoning
            .opencode
            .clone_from(&selection.reasoning);
    }
    let service = service(toolbox, &host);

    match operation {
        "reply" => {
            let reply = service
                .generate_reply(AiReplyRequest {
                    key: thread("1"),
                    instructions: Some(" Say yes. ".into()),
                    model: Some(selection),
                    style: None,
                })
                .await;
            assert_eq!(reply.expect("a reply").body, "<p>Yes {x}</p>");
        }
        "cleanup" => {
            let draft = service
                .clean_up_draft(AiCleanupRequest {
                    body: "<p>rough</p>".into(),
                    instructions: None,
                    model: Some(selection),
                    subject: "Rough".into(),
                })
                .await
                .expect("a draft");
            assert_eq!(draft.body, "<p>Clean</p>");
            assert_eq!(draft.subject, "Clean");
        }
        _ => {
            let labels = service.categorize_thread(thread("1")).await;
            assert!(labels.expect("an answer").is_empty());
        }
    }
    service.stop().await;
}

fn text(value: &Value) -> &str {
    value.as_str().expect("text")
}

/// The recording was made on a fixed day in Rome.
fn on_the_recorded_day(prompt: &str) -> String {
    Regex::new(r#"\{"currentDate":"\d{4}-\d{2}-\d{2}","deviceTimeZone":"[A-Za-z0-9_+/-]+"\}"#)
        .expect("compiles")
        .replace(
            prompt,
            r#"{"currentDate":"2026-01-02","deviceTimeZone":"Europe/Rome"}"#,
        )
        .into_owned()
}

#[tokio::test]
async fn every_request_is_the_one_the_typescript_app_makes() {
    let recorded = recorded();
    let generations = recorded["generations"].as_array().expect("a list");
    assert_eq!(generations.len(), 15);

    for recorded in generations {
        let operation = text(&recorded["operation"]);
        let provider = text(&recorded["provider"]);
        let answer = match operation {
            "reply" => BODY,
            "cleanup" => CLEANED,
            _ => LABELS,
        };
        let toolbox = Toolbox::new();
        toolbox.answer(answer);
        toolbox.install("codex", CODEX_WRITES);
        toolbox.install("claude", CLAUDE_WRITES);

        if provider == "opencode" {
            let said = json!({ "data": { "text": format!("Sure: {answer} Bye }}") } });
            let opencode = OpenCode::start(&toolbox, 200, said).await;
            run(&toolbox, operation, recorded).await;

            let requests = opencode.requests();
            assert!(requests.iter().all(|request| request.is_authorized));
            let mut sent = requests.last().expect("a request").clone();
            assert_eq!(sent.target, "POST /api/experimental/generate/text");
            sent.body["prompt"] = on_the_recorded_day(text(&sent.body["prompt"])).into();
            assert_eq!(sent.body, recorded["body"], "{operation}");
            continue;
        }

        run(&toolbox, operation, recorded).await;

        let folder = toolbox.read(&format!("{provider}.cwd")).expect("it ran");
        let folder = folder.trim();
        let args: Vec<String> = toolbox
            .args(provider)
            .iter()
            .map(|arg| arg.replace(folder, "$DIR").replace("/private$DIR", "$DIR"))
            .map(|arg| arg.replace(folder.trim_start_matches("/private"), "$DIR"))
            .collect();
        let expected = if provider == "codex" {
            without_tools(&recorded["args"])
        } else {
            without_browser(&recorded["args"])
        };
        assert_eq!(json!(args), expected, "{operation} {provider}");

        let stdin = toolbox.read(&format!("{provider}.stdin")).expect("it read");
        assert_eq!(
            on_the_recorded_day(&stdin),
            text(&recorded["stdin"]),
            "{operation} {provider}"
        );
        if provider == "codex" {
            let schema = toolbox.read("codex.schema").expect("a schema");
            assert_eq!(schema, text(&recorded["files"]["schema.json"]));
        }

        // The folder held the answer.
        assert!(folder.contains("kisa-ai-"));
        assert!(!Path::new(folder).exists());
    }
}
