//! A server with neither SPECIAL-USE nor folders the engine recognises: every action that needs
//! Trash, Spam or Archive refuses before touching mail.

use kisa_mail::ids::{SystemLabel, ThreadId, user_label_id};
use kisa_mail::labels::delete_label;
use kisa_mail::mutations::ThreadAction;

use crate::support::fake_server::FakeImapServer;
use crate::support::harness::{
    Account, OUTLOOK_CAPABILITIES, account_id, ending, folder, generic_message, generic_reply,
};

/// Server commands that change or remove mail.
const MUTATING: [&str; 9] = [
    "append ", "copy ", "create ", "delete ", "expunge ", "label ", "move ", "rename ", "store ",
];

/// One conversation: "x" in the Inbox with a second copy in Projects, and a reply "y" whose only
/// copy is in Projects.
async fn bare_server() -> (Account, ThreadId) {
    let mut account =
        Account::generic(&[folder("INBOX"), folder("Projects")], OUTLOOK_CAPABILITIES);
    account.server.deliver("INBOX", generic_message("x"));
    account.server.deliver("Projects", generic_message("x"));
    account.server.deliver("Projects", generic_reply("y", "x"));
    account.sync_fully().await;
    let (_, thread) = account.ids("x");

    (account, thread)
}

fn mutating_calls(server: &FakeImapServer) -> Vec<String> {
    let mut calls = server.calls();
    calls.retain(|call| MUTATING.iter().any(|command| call.starts_with(command)));
    calls
}

#[tokio::test]
async fn refuses_each_action_that_needs_a_missing_folder_without_changing_any_mail() {
    let refused = [
        ThreadAction::Trash,
        ThreadAction::MoveToSpam,
        // Archive.
        ThreadAction::SetLabel {
            label_id: SystemLabel::Inbox.into(),
            applied: false,
        },
        ThreadAction::DeleteForever,
        // x keeps its Inbox copy, but y's only copy would need Archive.
        ThreadAction::SetLabel {
            label_id: user_label_id("Projects"),
            applied: false,
        },
    ];

    for action in refused {
        let (mut account, thread) = bare_server().await;
        let before = account.store.copies(&account_id());

        let ended = account.act(&thread, action.clone()).await;

        assert_eq!(ending(&ended), "protocol", "{action:?}");
        assert!(mutating_calls(&account.server).is_empty(), "{action:?}");
        assert_eq!(account.store.copies(&account_id()), before, "{action:?}");
    }
}

#[tokio::test]
async fn has_nothing_to_bring_back_as_not_spam() {
    let (mut account, thread) = bare_server().await;
    let before = account.store.copies(&account_id());

    let ended = account.act(&thread, ThreadAction::MoveToInbox).await;

    assert_eq!(ending(&ended), "done");
    assert!(mutating_calls(&account.server).is_empty());
    assert_eq!(account.store.copies(&account_id()), before);
}

#[tokio::test]
async fn keeps_a_folder_it_has_no_archive_to_empty_into() {
    let (mut account, _) = bare_server().await;
    let before = account.store.copies(&account_id());

    let ended = delete_label(&mut account.scope(), &user_label_id("Projects")).await;

    assert_eq!(ending(&ended), "protocol");
    assert!(mutating_calls(&account.server).is_empty());
    assert_eq!(account.store.copies(&account_id()), before);
}
