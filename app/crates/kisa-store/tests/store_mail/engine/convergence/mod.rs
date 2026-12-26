//! The engine against a server that other clients change too. Each run is a seeded random sequence:
//! mail arriving, moving, being flagged, labelled and deleted behind Kisa's back, folders coming
//! and going, and Kisa's own actions between them. Some actions meet a change that lands just
//! before their command or just before they read its result back, some lose the server's answer or
//! that read, and some passes are cut short or run while mail changes under them.
//!
//! The claim: after every pass that nothing interrupted, the cache holds exactly what the server
//! holds. The server's side of that comparison is read from the fake itself, never through the code
//! being tested.
//!
//! The server is the fake. This shows the engine converging against what the fake models, not
//! against Gmail, iCloud or Outlook themselves.

mod compare;
mod explore;
mod rebuilt;
mod world;

use kisa_mail::MailError;
use kisa_mail::ids::{SystemLabel, Uid};
use kisa_mail::mutations::ThreadAction;
use kisa_mail::session::UidSelection;

use crate::support::fake_server::FakeMessage;
use crate::support::harness::{ALL_MAIL, Account, ending, generic_message, gmail_message};
use compare::against_server;
use explore::{Findings, explore};

/// A kind of server, and an account on it with nothing cached.
#[derive(Clone, Copy)]
pub struct Profile {
    pub account: fn() -> Account,
    pub name: &'static str,
}

const GMAIL: Profile = Profile {
    account: Account::gmail,
    name: "Gmail",
};
const ICLOUD: Profile = Profile {
    account: Account::icloud,
    name: "a server with mod-sequences",
};
const OUTLOOK: Profile = Profile {
    account: Account::outlook,
    name: "a server without mod-sequences",
};
const PROFILES: [Profile; 3] = [GMAIL, ICLOUD, OUTLOOK];

/// The least a server's sequences must have done for their result to count. Without this they
/// could pass on sequences where every action was refused and nothing was ever compared.
const LEAST_EXERCISED: [(&str, usize); 9] = [
    ("actions done", 60),
    ("answers lost", 5),
    ("changes landing mid-action", 5),
    ("changes landing on an action's read", 10),
    ("flag and label changes compared", 10),
    ("passes changing", 15),
    ("passes checked", 80),
    ("passes cut short", 5),
    ("reads dropped mid-action", 3),
];

fn assert_converged(found: &Findings, profile: Profile) {
    assert!(
        found.problems.is_empty(),
        "{} problems, the first of them:\n{}",
        found.problems.len(),
        found.problems[0]
    );

    for (what, least) in LEAST_EXERCISED {
        let count = found.counts.get(what).copied().unwrap_or_default();
        assert!(count >= least, "{}: {what} {count} times", profile.name);
    }
}

// A test for each server, because together they take longer than all other tests here.

#[tokio::test]
async fn random_changes_leave_the_cache_holding_what_gmail_holds() {
    assert_converged(&explore(GMAIL, false).await, GMAIL);
}

#[tokio::test]
async fn random_changes_leave_the_cache_holding_what_icloud_holds() {
    assert_converged(&explore(ICLOUD, false).await, ICLOUD);
}

#[tokio::test]
async fn random_changes_leave_the_cache_holding_what_outlook_holds() {
    assert_converged(&explore(OUTLOOK, false).await, OUTLOOK);
}

#[tokio::test]
async fn random_changes_on_gmail_leave_it_so_with_the_drift_repair_on_as_well() {
    assert_converged(&explore(GMAIL, true).await, GMAIL);
}

#[tokio::test]
async fn random_changes_on_icloud_leave_it_so_with_the_drift_repair_on_as_well() {
    assert_converged(&explore(ICLOUD, true).await, ICLOUD);
}

#[tokio::test]
async fn random_changes_on_outlook_leave_it_so_with_the_drift_repair_on_as_well() {
    assert_converged(&explore(OUTLOOK, true).await, OUTLOOK);
}

// ---------------------------------------------------------------- Single cases

/// The mailbox new mail lands in.
fn inbox_of(account: &Account) -> &'static str {
    if account.server.has_mailbox(ALL_MAIL) {
        ALL_MAIL
    } else {
        "INBOX"
    }
}

fn mail(account: &Account, id: u32) -> FakeMessage {
    if inbox_of(account) == ALL_MAIL {
        gmail_message(&(1000 + id).to_string(), &(500 + id).to_string())
    } else {
        generic_message(&format!("m{id}"))
    }
}

/// A fresh account whose first mail is cached.
async fn synced(profile: Profile) -> (Account, &'static str) {
    let mut account = (profile.account)();
    let path = inbox_of(&account);
    account.server.deliver(path, mail(&account, 1));
    account.sync_fully().await;

    (account, path)
}

/// Mail arrives, and the pass that caches it loses its connection before it saves the mailbox's
/// progress. Returns the UIDs it arrived under.
async fn cached_without_progress(account: &mut Account, ids: [u32; 2]) -> [Uid; 2] {
    let path = inbox_of(account);
    let uids = ids.map(|id| account.server.deliver(path, mail(account, id)));
    // The fetch of the new mail is by UID; the one after it is by range.
    account
        .server
        .drop_fetch(|_, selection| matches!(selection, UidSelection::Range { .. }));
    let cut_short = account.pass().await;
    account.server.clear_hooks();

    assert_eq!(ending(&cut_short), "connection");
    let cached = account.uids_in(path);
    assert!(uids.iter().all(|uid| cached.contains(uid)));

    uids
}

// What the sequences found when run in the hundreds. A pass caches arriving mail and saves how far
// the mailbox was read in separate steps. Cut short between them, it leaves copies the saved count
// does not include, and when such mail leaves the server before the next pass, the count the server
// gives matches the saved one. So a pass holds every copy cached at or above the saved UIDNEXT
// against the UIDs it lists there.
#[tokio::test]
async fn a_pass_cut_short_leaves_no_copy_behind_of_mail_that_left_before_the_next_pass() {
    for profile in PROFILES {
        let (mut account, path) = synced(profile).await;
        let [left, stayed] = cached_without_progress(&mut account, [2, 3]).await;
        account.server.expunge(path, left);

        account.sync_fully().await;

        assert_eq!(account.uids_in(path), [1, stayed], "{}", profile.name);
        assert!(against_server(&account).is_empty(), "{}", profile.name);
    }
}

#[tokio::test]
async fn a_pass_cut_short_leaves_none_behind_where_older_mail_is_not_cached_yet() {
    for profile in PROFILES {
        // The walk has not started: the first mail is on the server and not cached, and the mail
        // that arrived after it is.
        let mut account = (profile.account)();
        let path = inbox_of(&account);
        account.server.deliver(path, mail(&account, 1));
        account.pass().await.expect("the pass ends");
        account.server.deliver(path, mail(&account, 2));
        account.pass().await.expect("the pass ends");
        let [left, stayed] = cached_without_progress(&mut account, [3, 4]).await;
        account.server.expunge(path, left);

        account.pass().await.expect("the pass ends");

        assert_eq!(account.uids_in(path), [2, stayed], "{}", profile.name);
    }
}

// A flag or label change reads its copies back from the server, so what it caches is what the
// server holds, with another client's change to the same copy in it. Written as Kisa expected the
// server to have applied it, the row would be one the server never held, until a pass read the copy
// again.
#[tokio::test]
async fn an_action_caches_a_copy_another_client_changed_meanwhile_as_the_server_holds_it() {
    for profile in PROFILES {
        let (mut account, path) = synced(profile).await;
        let thread = account.threads().remove(0);
        // Kisa marks a read message unread just as another client stars it.
        account
            .server
            .before_next_command(move |server| server.set_flags(path, 1, &["\\Seen", "\\Flagged"]));

        account
            .act(&thread, ThreadAction::SetRead { read: false })
            .await
            .expect("the server takes the action");
        assert!(against_server(&account).is_empty(), "{}", profile.name);

        account.sync_fully().await;
        let labels = account.thread(thread.as_str()).label_ids;
        assert!(against_server(&account).is_empty(), "{}", profile.name);
        assert!(labels.iter().any(|label| *label == SystemLabel::Starred));
        assert!(labels.iter().any(|label| *label == SystemLabel::Unread));
    }
}

/// Whether a server can cause a piece of work to end this way.
fn is_expected<T>(ended: &Result<T, MailError>) -> bool {
    matches!(
        ending(ended),
        "done" | "mailbox missing" | "connection" | "protocol"
    )
}
