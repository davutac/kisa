//! A command names mail by UID, and a UID names a message only under the UIDVALIDITY it was cached
//! under. In a mailbox rebuilt since, the same UID is other mail. So every such command carries the
//! UIDVALIDITY of the copies it names, and is refused before anything is sent when the mailbox has
//! another. The pass that follows starts the mailbox over.

use kisa_mail::ids::{MailboxRole, SystemLabel, ThreadId};
use kisa_mail::mutations::{ThreadAction, apply_thread_action};

use super::compare::{Copies, against_server, server_copies};
use super::{PROFILES, Profile, mail, synced};
use crate::support::harness::{Account, account_id, ending};
use crate::support::memory_store::BodyState;

/// Two mails are cached in one mailbox. Elsewhere the first is deleted and the mailbox is rebuilt,
/// so the first mail's UID is the second mail now. Returns the first mail's conversation and what
/// the server holds.
async fn rebuilt(profile: Profile, trashed: bool) -> (Account, ThreadId, Copies) {
    let (mut account, mut path) = {
        let (account, path) = synced(profile).await;
        (account, path.to_owned())
    };
    account.server.deliver(&path, mail(&account, 2));
    account.sync_fully().await;

    if trashed {
        let threads = account.threads();
        apply_thread_action(&mut account.scope(), &threads, ThreadAction::Trash)
            .await
            .expect("both are trashed");
        account.sync_fully().await;
        path = account
            .store
            .mailboxes(&account_id())
            .into_iter()
            .find(|record| record.role == MailboxRole::Trash)
            .expect("there is a Trash")
            .path;
    }

    let first = account
        .store
        .copies(&account_id())
        .into_iter()
        .find(|copy| copy.path == path && copy.location.uid == 1)
        .and_then(|copy| account.message(copy.location.message_id.as_str()))
        .expect("the first mail is cached")
        .metadata
        .thread_id;
    account.server.expunge(&path, 1);
    account.server.reset_uid_validity(&path);
    let held = server_copies(&account);

    (account, first, held)
}

#[tokio::test]
async fn refuses_a_change_in_a_mailbox_rebuilt_since_and_leaves_the_other_mail_as_it_is() {
    let star = ThreadAction::SetLabel {
        label_id: SystemLabel::Starred.into(),
        applied: true,
    };
    // Each action, and whether the mail is in Trash when the mailbox is rebuilt.
    let changes = [
        (star, false),
        (ThreadAction::Trash, false),
        (ThreadAction::DeleteForever, true),
    ];

    for profile in PROFILES {
        for (action, trashed) in changes.clone() {
            let (mut account, first, held) = rebuilt(profile, trashed).await;

            let ended = account.act(&first, action.clone()).await;
            let after = server_copies(&account);
            account.sync_fully().await;

            let case = format!("{action:?} on {}", profile.name);
            assert_eq!(held.len(), 1, "{case}");
            assert_eq!(after, held, "{case}");
            assert_eq!(ending(&ended), "mailbox missing", "{case}");
            assert!(against_server(&account).is_empty(), "{case}");
        }
    }
}

#[tokio::test]
async fn stores_no_body_from_a_mailbox_rebuilt_since_where_it_would_be_other_mails() {
    for profile in PROFILES {
        let (mut account, _, _) = rebuilt(profile, false).await;

        let ended = account.bodies().await;

        assert_eq!(ending(&ended), "mailbox missing", "{}", profile.name);
        let messages = account.store.messages(&account_id());
        assert_eq!(messages.len(), 2);
        assert!(messages.iter().all(|one| one.body == BodyState::None));
    }
}
