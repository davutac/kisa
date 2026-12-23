//! Which labels a model's answer may add.

use std::sync::atomic::Ordering;

use kisa_contracts::ThreadId;

use crate::support::host::FakeHost;
use crate::support::toolbox::{CODEX_WRITES, Toolbox};
use crate::support::{ACCOUNT, account, label_id, service, thread};

const BOTH_LABELS: &str = r#"{"labelIds":["u:Food","u:Work/\"A\""]}"#;

fn toolbox(answer: &str) -> Toolbox {
    let toolbox = Toolbox::new();
    toolbox.install("codex", CODEX_WRITES);
    toolbox.answer(answer);
    toolbox
}

#[tokio::test]
async fn only_missing_labels_are_added_and_only_to_that_conversation() {
    let toolbox = toolbox(BOTH_LABELS);
    let host = FakeHost::new();
    let service = service(&toolbox, &host);

    let added = service.categorize_thread(thread("1")).await;

    let work = label_id("u:Work/\"A\"");
    assert_eq!(added, Ok(vec![work.clone()]));
    assert_eq!(
        *host.added.lock().expect("not poisoned"),
        [(thread("1"), work)]
    );
    service.stop().await;
}

#[tokio::test]
async fn an_answer_with_anything_wrong_changes_nothing() {
    let cases = [
        (r#"["u:Work/\"A\"","u:Made up"]"#, "an unknown label id"),
        (r#"["u:Work/\"A\"","INBOX"]"#, "an unknown label id"),
        (r#"["u:Work/\"A\"","u:Work/\"A\""]"#, "duplicate label ids"),
        (r#"["u:Work/\"A\"",""]"#, "an empty label id"),
        (r#"["a","b","c","d"]"#, "more than three label ids"),
    ];

    for (labels, problem) in cases {
        let toolbox = toolbox(&format!(r#"{{"labelIds":{labels}}}"#));
        let host = FakeHost::new();
        let service = service(&toolbox, &host);

        let error = service.categorize_thread(thread("1")).await;

        assert_eq!(
            error.expect_err("it is refused").message(),
            format!("The AI categorization response contained {problem}")
        );
        assert_eq!(host.added_labels(), [""; 0]);
        service.stop().await;
    }
}

/// Runs the queue for one new conversation, with the account's switch found on `times`.
async fn new_mail(toolbox: &Toolbox, times: usize) -> Vec<String> {
    let host = FakeHost::new();
    host.automatic_answers.store(times, Ordering::Relaxed);
    let service = service(toolbox, &host);
    let thread_ids = [ThreadId::new("1").expect("not empty")];

    service.new_conversations(&account(ACCOUNT), &thread_ids);
    // They are taken in turn, so the first is over when the second is looked at.
    service.new_conversations(&account("other@example.com"), &thread_ids);
    host.other_account_asked.notified().await;
    service.stop().await;
    host.added_labels()
}

#[tokio::test]
async fn new_mail_is_shown_to_a_model_only_if_the_account_allows_it() {
    let toolbox = toolbox(BOTH_LABELS);

    assert_eq!(new_mail(&toolbox, 0).await, [""; 0]);
    assert_eq!(toolbox.read("codex.args"), None);

    // Switched off while the model was choosing.
    assert_eq!(new_mail(&toolbox, 1).await, [""; 0]);
    assert!(toolbox.read("codex.args").is_some());

    assert_eq!(new_mail(&toolbox, 2).await, ["u:Work/\"A\""]);
}
