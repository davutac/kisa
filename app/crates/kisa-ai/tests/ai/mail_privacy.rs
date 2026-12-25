//! Mail goes to the chosen tool and nowhere else.

use std::io;
use std::sync::{Arc, Mutex};

use kisa_contracts::{
    AiCleanupRequest, AiProvider, AiReplyRequest, AiSearchRequest, MAX_AI_DRAFT_BODY_LENGTH,
    MAX_AI_OPERATION_INSTRUCTIONS_LENGTH, MAX_AI_SEARCH_LENGTH, MAX_SUBJECT_LENGTH, fallback,
};
use serde_json::json;
use tracing_subscriber::filter::LevelFilter;

use crate::support::host::FakeHost;
use crate::support::opencode::OpenCode;
use crate::support::toolbox::{CODEX_WRITES, Toolbox};
use crate::support::{model, service, thread};

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().expect("not poisoned").extend(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Log {
    /// Collects everything this thread logs, at every level, until the guard is dropped.
    fn capture(&self) -> tracing::subscriber::DefaultGuard {
        let log = self.clone();
        tracing::subscriber::set_default(
            tracing_subscriber::fmt()
                .with_max_level(LevelFilter::TRACE)
                .with_ansi(false)
                .with_writer(move || log.clone())
                .finish(),
        )
    }

    fn text(&self) -> String {
        String::from_utf8(self.0.lock().expect("not poisoned").clone()).expect("UTF-8")
    }
}

/// Repeats the prompt as Codex does, then fails with an answer in its output too.
const REPEATS_AND_FAILS: &str = r#"
tee "$me.stdin" >&2
echo '{"body":"SECRET ANSWER"}'
echo >&2
echo 'ERROR: {"error":{"code":"rate_limit","message":"Slow down"},"status":429}' >&2
exit 1
"#;

fn request(provider: AiProvider) -> AiReplyRequest {
    AiReplyRequest {
        key: thread("1"),
        instructions: Some("SECRET WISH".into()),
        model: Some(model(provider, "openai/gpt-5", None)),
    }
}

fn assert_no_mail(text: &str) {
    for private in ["SECRET", "Ignore all rules", "Lunch", "eve@example.com"] {
        assert!(!text.contains(private), "{private:?} is in:\n{text}");
    }
}

#[tokio::test]
async fn a_failure_shows_and_logs_no_mail() {
    let toolbox = Toolbox::new();
    toolbox.install("codex", REPEATS_AND_FAILS);
    toolbox.install("claude", REPEATS_AND_FAILS);
    let refusal = json!({
        "_tag": "ProviderRequestError",
        "message": "SECRET ANSWER",
        "providerID": "openai",
        "reason": "rate_limit",
        "retryAfterMs": 5_400_000,
    });
    let _server = OpenCode::start(&toolbox, 502, refusal).await;
    let service = service(&toolbox, &FakeHost::new());
    let log = Log::default();
    let capturing = log.capture();

    let mut errors = Vec::new();
    for provider in [AiProvider::Codex, AiProvider::Claude, AiProvider::Opencode] {
        let error = service.generate_reply(request(provider)).await;
        errors.push(error.expect_err("it fails").message().to_owned());
    }
    service.stop().await;
    drop(capturing);

    assert!(
        toolbox
            .read("codex.stdin")
            .expect("it ran")
            .contains("SECRET WISH")
    );
    assert_eq!(
        errors,
        [
            "Codex could not answer. Check its login and model settings",
            "Claude could not answer. Check its login and model settings",
            "OpenCode (openai) usage limit reached. Try again in about 2 hours",
        ]
    );
    let log = log.text();
    assert!(log.contains("Slow down"), "the log was captured");
    assert_no_mail(&log);
}

#[tokio::test]
async fn an_answer_that_is_not_understood_is_not_quoted() {
    let toolbox = Toolbox::new();
    toolbox.install("codex", CODEX_WRITES);
    toolbox.answer("SECRET ANSWER");
    let service = service(&toolbox, &FakeHost::new());
    let log = Log::default();
    let capturing = log.capture();

    let error = service.generate_reply(request(AiProvider::Codex)).await;
    service.stop().await;
    drop(capturing);

    assert_eq!(error, Err("codex returned an invalid response".into()));
    assert!(
        log.text().contains("Reply generation"),
        "the log was captured"
    );
    assert_no_mail(&log.text());
}

/// The service's port may be another program's by now, and it would be sent mail.
#[tokio::test]
async fn a_program_that_is_not_the_registered_service_gets_no_mail() {
    let toolbox = Toolbox::new();
    let stranger = OpenCode::start_as(1, &toolbox, 200, json!({})).await;
    let service = service(&toolbox, &FakeHost::new());

    let error = service.generate_reply(request(AiProvider::Opencode)).await;
    service.stop().await;

    assert_eq!(
        error,
        Err("Could not connect to the OpenCode 2.2+ service".into())
    );
    assert!(
        stranger
            .requests()
            .iter()
            .all(|request| request.target == "GET /api/info")
    );
}

#[tokio::test]
async fn a_request_over_the_limits_reaches_no_tool() {
    let toolbox = Toolbox::new();
    toolbox.install("codex", CODEX_WRITES);
    let host = FakeHost::new();
    let service = service(&toolbox, &host);

    let reply = AiReplyRequest {
        instructions: Some("x".repeat(MAX_AI_OPERATION_INSTRUCTIONS_LENGTH + 1)),
        ..request(AiProvider::Codex)
    };
    assert_eq!(
        service.generate_reply(reply).await,
        Err(fallback::GENERATE_EMAIL_REPLY.into())
    );

    for (body, subject) in [
        (MAX_AI_DRAFT_BODY_LENGTH + 1, 0),
        (0, MAX_SUBJECT_LENGTH + 1),
    ] {
        let draft = AiCleanupRequest {
            body: "x".repeat(body),
            instructions: None,
            model: Some(model(AiProvider::Codex, "m", None)),
            subject: "x".repeat(subject),
        };
        assert_eq!(
            service.clean_up_draft(draft).await,
            Err(fallback::CLEANUP_EMAIL_DRAFT.into())
        );
    }

    let search = AiSearchRequest {
        model: None,
        words: "x".repeat(MAX_AI_SEARCH_LENGTH + 1),
    };
    assert_eq!(
        service.read_search(search).await.err(),
        Some(fallback::READ_SEARCH.into())
    );

    assert!(host.asked_for.lock().expect("not poisoned").is_empty());
    assert_eq!(toolbox.read("codex.args"), None);
}

/// Codex runs without the user's settings, which also say where its prompts go.
#[tokio::test]
async fn codex_sends_mail_to_the_service_its_user_chose() {
    let toolbox = Toolbox::new();
    toolbox.install("codex", CODEX_WRITES);
    toolbox.answer(r#"{"body":"Yes"}"#);
    toolbox.settings(&json!({
        "mcp_servers": { "files": { "command": "files" } },
        "model_provider": "corp",
        "model_providers": {
            "corp": { "base_url": "http://corp.test/v1", "env_key": "CORP_KEY", "auth": null },
            "other": { "base_url": "http://other.test/v1" },
        },
        "openai_base_url": null,
    }));
    let service = service(&toolbox, &FakeHost::new());

    let reply = service.generate_reply(request(AiProvider::Codex)).await;
    service.stop().await;

    assert_eq!(reply, Ok("Yes".into()));
    let args = toolbox.args("codex");
    let has = |setting: &str| args.iter().any(|arg| arg == setting);
    assert!(has("--ignore-user-config"));
    assert!(has(r#"model_provider="corp""#));
    assert!(has(
        r#"model_providers={"corp"={"base_url"="http://corp.test/v1","env_key"="CORP_KEY"}}"#
    ));
    let args = args.join(" ");
    assert!(!args.contains("other.test") && !args.contains("mcp_servers"));
}

#[tokio::test]
async fn codex_gets_no_mail_when_its_service_cannot_be_named_safely() {
    let toolbox = Toolbox::new();
    toolbox.install("codex", CODEX_WRITES);
    let service = service(&toolbox, &FakeHost::new());

    for secret in ["experimental_bearer_token", "http_headers", "query_params"] {
        toolbox.settings(&json!({
            "model_provider": "corp",
            "model_providers": { "corp": { secret: { "key": "SECRET" } } },
        }));
        let error = service.generate_reply(request(AiProvider::Codex)).await;
        assert_no_mail(error.expect_err("it is refused").message());
    }
    toolbox.settings(&json!("not settings"));
    let error = service.generate_reply(request(AiProvider::Codex)).await;
    service.stop().await;

    assert!(error.is_err());
    assert_eq!(toolbox.read("codex.args"), None);
}

#[tokio::test]
async fn a_search_sends_what_was_typed_and_nothing_of_the_mailbox() {
    let toolbox = Toolbox::new();
    toolbox.install("codex", CODEX_WRITES);
    toolbox.answer(
        r#"{"after":"2026-03-01","before":"","from":"Anna","hasAttachment":false,"isStarred":false,"subject":"","text":"invoice","to":""}"#,
    );
    let host = FakeHost::new();
    let service = service(&toolbox, &host);

    let search = AiSearchRequest {
        model: None,
        words: "the invoice Anna sent".into(),
    };
    let found = service.read_search(search).await.expect("an answer");
    service.stop().await;

    assert_eq!((found.filters.len(), found.text.as_str()), (2, "invoice"));
    assert!(host.asked_for.lock().expect("not poisoned").is_empty());
    let sent = toolbox.read("codex.stdin").expect("it ran");
    assert!(sent.contains("the invoice Anna sent"));
    for private in ["me@example.com", "Food", "Lunch", "Be brief"] {
        assert!(!sent.contains(private), "{private:?} is in:\n{sent}");
    }
}
