pub mod host;
pub mod opencode;
pub mod toolbox;

use std::sync::Arc;

use kisa_ai::AiService;
use kisa_contracts::{
    AccountId, AiModelSelection, AiProvider, LabelId, StyleExample, StyleExampleId, ThreadId,
    ThreadKey, ThreadSummary, WritingStyle, WritingStyleId,
};
use serde_json::Value;

use host::FakeHost;
use toolbox::Toolbox;

pub const ACCOUNT: &str = "me@example.com";

pub fn account(address: &str) -> AccountId {
    AccountId::new(address).expect("not empty")
}

pub fn thread(id: &str) -> ThreadKey {
    ThreadKey {
        account_id: account(ACCOUNT),
        thread_id: ThreadId::new(id).expect("not empty"),
    }
}

pub fn summary(id: &str) -> ThreadSummary {
    let key = thread(id);
    ThreadSummary {
        account_id: key.account_id,
        attachments: Vec::new(),
        from: "Eve <eve@example.com>".into(),
        has_attachments: false,
        has_one_time_code: false,
        is_unread: true,
        labels: Vec::new(),
        latest_at: 2000,
        message_count: 2,
        places: Vec::new(),
        snippet: "At noon?".into(),
        subject: "Lunch".into(),
        thread_id: key.thread_id,
    }
}

/// One with an example of the user's.
pub fn style(id: &str, is_generic: bool) -> WritingStyle {
    WritingStyle {
        id: WritingStyleId::new(id).expect("not empty"),
        name: id.into(),
        instructions: format!("Sounds {id}."),
        examples: vec![StyleExample {
            id: StyleExampleId(1),
            account_id: account(ACCOUNT),
            text: format!("Example of {id}"),
        }],
        is_generic,
    }
}

pub fn label_id(id: &str) -> LabelId {
    LabelId::new(id).expect("not empty")
}

pub fn model(provider: AiProvider, model: &str, reasoning: Option<&str>) -> AiModelSelection {
    AiModelSelection {
        model: model.into(),
        provider,
        reasoning: reasoning.map(str::to_owned),
    }
}

pub fn service(toolbox: &Toolbox, host: &Arc<FakeHost>) -> AiService {
    AiService::new(toolbox.options(), host.clone())
}

/// What the TypeScript app started and sent, recorded by running its code against scripts like
/// the ones here. `$DIR` stands for the temporary folder.
pub fn recorded() -> Value {
    serde_json::from_str(include_str!("../typescript.json")).expect("the recording is JSON")
}
