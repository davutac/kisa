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
async fn giving_up_ends_the_tool_and_everything_it_started() {
    let toolbox = Toolbox::new();
    toolbox.install("codex", NEVER_ENDS);
    let (started, ended) = toolbox.watch();
    let service = service(&toolbox, &FakeHost::new());

    tokio::select! {
        _ = reply(&service) => panic!("the tool never answers"),
        started = started => started.expect("the tool starts"),
    }

    timeout(PATIENCE, ended)
        .await
        .expect("every process is gone")
        .expect("the watch works");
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

/// The clock is paused, so three minutes pass as soon as everything waits.
#[tokio::test(start_paused = true)]
async fn a_tool_that_hangs_is_ended() {
    let toolbox = Toolbox::new();
    toolbox.install("codex", "exec sleep 600");

    let service = service(&toolbox, &FakeHost::new());

    assert_eq!(
        reply(&service).await,
        Err("codex AI request timed out".into())
    );
    service.stop().await;
}

#[tokio::test]
async fn a_tool_that_floods_is_ended() {
    let toolbox = Toolbox::new();
    toolbox.install("codex", "exec yes");
    let service = service(&toolbox, &FakeHost::new());

    let answer = timeout(PATIENCE, reply(&service)).await.expect("it ends");

    assert_eq!(answer, Err("codex AI request failed".into()));
    service.stop().await;
}
