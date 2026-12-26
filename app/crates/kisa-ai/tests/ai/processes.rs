//! A tool never outlives the wish for its answer.

use std::time::Duration;

use kisa_ai::AiService;
use kisa_contracts::{AiProvider, AiReplyRequest, Reply, fallback};
use tokio::time::timeout;

use crate::support::host::FakeHost;
use crate::support::toolbox::{NEVER_ENDS, Toolbox};
use crate::support::{model, service, thread};

/// Far longer than anything here takes; only a failing test waits for it.
const PATIENCE: Duration = Duration::from_secs(30);

async fn reply(service: &AiService) -> Reply<String> {
    service
        .generate_reply(AiReplyRequest {
            key: thread("1"),
            instructions: None,
            model: Some(model(AiProvider::Codex, "m", None)),
            style: None,
        })
        .await
        .map(|reply| reply.body)
}

#[tokio::test]
async fn quitting_leaves_nothing_running_and_starts_nothing() {
    let toolbox = Toolbox::new();
    toolbox.install("codex", NEVER_ENDS);
    let (started, ended) = toolbox.watch();
    let service = service(&toolbox, &FakeHost::new());

    let (reply_at_quit, ()) = tokio::join!(reply(&service), async {
        started.await.expect("the tool starts");
        service.stop().await;
    });

    assert_eq!(reply_at_quit, Err(fallback::GENERATE_EMAIL_REPLY.into()));
    timeout(PATIENCE, ended)
        .await
        .expect("every process is gone")
        .expect("the watch works");

    std::fs::remove_file(toolbox.path("codex.args")).expect("it had run");
    assert!(reply(&service).await.is_err());
    assert_eq!(toolbox.read("codex.args"), None);
}
