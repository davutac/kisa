//! What the user does to conversations, on the server and in the cache.

use kisa_mail::ids::{LabelId, MessageId, SystemLabel, ThreadId, Uid, user_label_id};
use kisa_mail::mutations::{
    Applied, Found, KnownCopy, SavedAction, ThreadAction, apply_saved_action, apply_thread_action,
    partition_reportable_threads,
};
use kisa_mail::session::{FetchFields, UidSelection};
use kisa_mail::store::ThreadChanges;
use kisa_mail::sync::skeleton_step;

use crate::support::fake_server::FetchCall;
use crate::support::harness::{
    ALL_MAIL, Account, ICLOUD_MAILBOXES, SPAM, TRASH, account_id, act_on_threads, ending,
    generic_message, generic_reply, gmail_message, label_names, message_id, messages_of, special,
    thread_id, with_flags, with_labels,
};
use crate::support::memory_store::BodyState;

fn label(label_id: impl Into<LabelId>, applied: bool) -> ThreadAction {
    ThreadAction::SetLabel {
        label_id: label_id.into(),
        applied,
    }
}

async fn done(account: &mut Account, thread: &ThreadId, action: ThreadAction) {
    account
        .act(thread, action)
        .await
        .expect("the server takes the action");
}

/// A synced Gmail account with one read message, in the Inbox, for each id.
async fn gmail(ids: &[&str]) -> Account {
    let mut account = Account::gmail();

    for id in ids {
        account.server.deliver(ALL_MAIL, gmail_message(id, id));
    }

    account.sync_fully().await;

    account
}

/// A synced iCloud account with these messages, each an id and its mailbox.
async fn icloud(messages: &[(&str, &'static str)]) -> Account {
    let mut account = Account::icloud_without_condstore();

    for (id, path) in messages {
        account.server.deliver(path, generic_message(id));
    }

    account.sync_fully().await;

    account
}

/// The same with one message in several mailboxes, and its ids.
async fn icloud_message(id: &str, paths: &[&'static str]) -> (Account, MessageId, ThreadId) {
    let messages: Vec<_> = paths.iter().map(|path| (id, *path)).collect();
    let account = icloud(&messages).await;
    let (message, thread) = account.ids(id);

    (account, message, thread)
}

/// A message's cached copies: where each is, whether it has `\Flagged`, and its labels.
fn cached_copies(account: &Account, id: &MessageId) -> Vec<(String, bool, Vec<String>)> {
    account
        .copies_of(id)
        .into_iter()
        .map(|copy| {
            let flagged = copy.location.flags.iter().any(|flag| flag == "\\Flagged");

            (copy.path, flagged, label_names(&copy.location.label_ids))
        })
        .collect()
}

fn uids_of(account: &Account, id: &MessageId, path: &str) -> Vec<Uid> {
    account
        .copies_of(id)
        .into_iter()
        .filter(|copy| copy.path == path)
        .map(|copy| copy.location.uid)
        .collect()
}

// ---------------------------------------------------------------- Gmail

#[tokio::test]
async fn adds_and_removes_a_user_label_on_the_all_mail_copy() {
    let mut account = gmail(&["600"]).await;
    let thread = thread_id("600");

    done(&mut account, &thread, label(user_label_id("Work"), true)).await;
    let call = format!("label {ALL_MAIL} add Work");
    assert!(account.server.has_call(&call));
    assert_eq!(account.thread_labels("600"), ["INBOX", "u:Work"]);

    done(&mut account, &thread, label(user_label_id("Work"), false)).await;
    assert_eq!(account.thread_labels("600"), ["INBOX"]);
    // The server agrees, so the next sync has nothing to report.
    assert_eq!(account.pass().await, Ok(ThreadChanges::default()));
}

#[tokio::test]
async fn archives_by_removing_inbox_and_stars_with_flagged() {
    let mut account = gmail(&["610"]).await;
    let thread = thread_id("610");

    done(&mut account, &thread, label(SystemLabel::Inbox, false)).await;
    done(&mut account, &thread, label(SystemLabel::Starred, true)).await;

    let archived = format!("label {ALL_MAIL} remove \\Inbox");
    let starred = format!("store {ALL_MAIL} add \\Flagged");
    assert!(account.server.has_call(&archived) && account.server.has_call(&starred));
    assert!(!account.thread("610").places.is_in_inbox);
    assert_eq!(account.thread_labels("610"), ["STARRED"]);
    assert_eq!(account.pass().await, Ok(ThreadChanges::default()));
}

#[tokio::test]
async fn trashes_a_conversation_without_losing_its_body_then_restores_it() {
    let mut account = gmail(&["620"]).await;
    account.bodies().await.expect("bodies download");
    let thread = thread_id("620");

    done(&mut account, &thread, ThreadAction::Trash).await;
    let trashed = format!("move {ALL_MAIL} -> {TRASH}");
    assert!(account.server.has_call(&trashed));
    assert!(account.thread("620").places.is_in_trash);
    let message = account.message("620").expect("it stays cached");
    assert_eq!(message.body, BodyState::Ready);

    done(&mut account, &thread, ThreadAction::MoveToInbox).await;
    let restored = format!("move {TRASH} -> INBOX");
    assert!(account.server.has_call(&restored));
    let places = account.thread("620").places;
    assert!(places.is_in_inbox && !places.is_in_trash);
}

#[tokio::test]
async fn reports_spam_and_brings_it_back_as_not_spam() {
    let mut account = gmail(&["630"]).await;
    let (message, thread) = (message_id("630"), thread_id("630"));

    done(&mut account, &thread, ThreadAction::MoveToSpam).await;
    assert!(account.thread("630").places.is_in_spam);
    assert_eq!(account.paths_of(&message), [SPAM]);

    done(&mut account, &thread, ThreadAction::MoveToInbox).await;
    let places = account.thread("630").places;
    assert!(places.is_in_inbox && !places.is_in_spam);
    assert_eq!(account.paths_of(&message), [ALL_MAIL]);
}

#[tokio::test]
async fn reports_spam_without_moving_the_users_own_reply() {
    let mut account = Account::gmail();
    account
        .server
        .deliver(ALL_MAIL, gmail_message("800", "800"));
    let reply = with_labels(gmail_message("801", "800"), &["\\Sent"]);
    account.server.deliver(ALL_MAIL, reply);
    account.sync_fully().await;
    let thread = thread_id("800");

    done(&mut account, &thread, ThreadAction::MoveToSpam).await;
    assert_eq!(account.paths_of(&message_id("800")), [SPAM]);
    assert_eq!(account.paths_of(&message_id("801")), [ALL_MAIL]);
    assert!(account.thread("800").places.is_in_spam);

    done(&mut account, &thread, ThreadAction::MoveToInbox).await;
    assert_eq!(account.paths_of(&message_id("800")), [ALL_MAIL]);
    let places = account.thread("800").places;
    assert!(places.is_in_inbox && !places.is_in_spam);
}

#[tokio::test]
async fn deletes_forever_only_what_is_in_spam_or_trash() {
    let mut account = gmail(&["640"]).await;
    let thread = thread_id("640");

    let refused = account.act(&thread, ThreadAction::DeleteForever).await;
    assert_eq!(ending(&refused), "protocol");
    assert!(account.has_thread("640"));

    done(&mut account, &thread, ThreadAction::Trash).await;
    done(&mut account, &thread, ThreadAction::DeleteForever).await;
    let expunged = format!("expunge {TRASH}");
    assert!(account.server.has_call(&expunged));
    assert!(!account.has_thread("640"));
}

#[tokio::test]
async fn deletes_forever_while_older_mail_is_still_being_walked() {
    let mut account = Account::gmail();

    for id in 700..1300 {
        let id = id.to_string();
        account.server.deliver(ALL_MAIL, gmail_message(&id, &id));
    }

    account.pass().await.expect("the pass ends");
    skeleton_step(&mut account.scope()).await.expect("a step");
    let thread = thread_id("1299");

    done(&mut account, &thread, ThreadAction::Trash).await;
    done(&mut account, &thread, ThreadAction::DeleteForever).await;

    assert!(!account.has_thread("1299"));
    assert!(account.message("1299").is_none());
}

#[tokio::test]
async fn refuses_a_label_the_account_does_not_have() {
    let mut account = gmail(&["660"]).await;
    let thread = thread_id("660");

    let missing = account
        .act(&thread, label(user_label_id("Missing"), true))
        .await;
    let system = account.act(&thread, label(SystemLabel::Sent, true)).await;

    assert_eq!(ending(&missing), "protocol");
    assert_eq!(ending(&system), "protocol");
}

#[tokio::test]
async fn marks_several_conversations_read_in_one_action() {
    let mut account = Account::gmail();

    for id in ["650", "651"] {
        let unread = with_flags(gmail_message(id, id), &[]);
        account.server.deliver(ALL_MAIL, unread);
    }

    account.sync_fully().await;
    let threads = [thread_id("650"), thread_id("651")];

    let changes = act_on_threads(
        &mut account.scope(),
        &threads,
        &ThreadAction::SetRead { read: true },
    )
    .await
    .expect("the server takes the action");

    assert!(
        threads
            .iter()
            .all(|thread| changes.changed.contains(thread))
    );
    assert_eq!(account.server.calls_starting("store").len(), 1);
    assert_eq!(account.unread_threads(), 0);
}

#[tokio::test]
async fn reads_a_change_back_with_one_fetch_of_the_copies_it_was_made_on() {
    let mut account = gmail(&["670", "671"]).await;
    account.server.forget_fetches();

    let unread = ThreadAction::SetRead { read: false };
    done(&mut account, &thread_id("671"), unread).await;

    assert_eq!(
        account.server.fetches(),
        [FetchCall {
            changed_since: None,
            fields: FetchFields {
                flags: true,
                gmail: true,
                ..FetchFields::default()
            },
            path: ALL_MAIL.to_owned(),
            selection: UidSelection::Uids(vec![2]),
        }]
    );
    assert!(account.thread("671").is_unread);
}

#[tokio::test]
async fn caches_what_the_server_made_of_a_change_not_what_was_asked_for() {
    let mut account = gmail(&["672"]).await;
    // Another client files the message under Work as Kisa stars it.
    account
        .server
        .before_next_command(|server| server.set_gmail_labels(ALL_MAIL, 1, &["\\Inbox", "Work"]));

    let star = label(SystemLabel::Starred, true);
    done(&mut account, &thread_id("672"), star).await;

    let copies = cached_copies(&account, &message_id("672"));
    let [(path, true, labels)] = copies.as_slice() else {
        panic!("one starred copy is cached");
    };
    assert_eq!(path, ALL_MAIL);
    assert_eq!(labels, &["INBOX", "STARRED", "u:Work"]);
}

#[tokio::test]
async fn keeps_a_copy_in_trash_filed_under_trash_when_its_flags_are_read_back() {
    let mut account = gmail(&["673"]).await;
    let thread = thread_id("673");
    done(&mut account, &thread, ThreadAction::Trash).await;

    done(&mut account, &thread, label(SystemLabel::Starred, true)).await;

    let copies = cached_copies(&account, &message_id("673"));
    let [(path, true, labels)] = copies.as_slice() else {
        panic!("one starred copy is cached");
    };
    assert_eq!(path, TRASH);
    assert!(labels.iter().any(|label| label == "TRASH"));
    assert!(labels.iter().any(|label| label == "STARRED"));
}

#[tokio::test]
async fn drops_a_copy_that_left_the_server_before_the_change_reached_it() {
    let mut account = gmail(&["674", "675"]).await;
    account
        .server
        .before_next_command(|server| server.expunge(ALL_MAIL, 1));

    let unread = ThreadAction::SetRead { read: false };
    done(&mut account, &thread_id("674"), unread).await;

    assert!(account.copies_of(&message_id("674")).is_empty());
    assert_eq!(account.copies_of(&message_id("675")).len(), 1);
}

// ---------------------------------------------------------------- Other servers

#[tokio::test]
async fn keeps_a_folders_copy_filed_under_it_when_its_flags_are_read_back() {
    let (mut account, message, thread) = icloud_message("kept", &["Receipts"]).await;

    done(&mut account, &thread, label(SystemLabel::Starred, true)).await;

    let copies = cached_copies(&account, &message);
    let labels = vec!["STARRED".to_owned(), "u:Receipts".to_owned()];
    assert_eq!(copies, [("Receipts".to_owned(), true, labels)]);
}

#[tokio::test]
async fn archives_by_moving_the_inbox_copy_to_archive_and_back() {
    let (mut account, message, thread) = icloud_message("a", &["INBOX"]).await;

    done(&mut account, &thread, label(SystemLabel::Inbox, false)).await;
    assert!(account.server.has_call("move INBOX -> Archive"));
    assert!(!account.thread(thread.as_str()).places.is_in_inbox);
    assert_eq!(account.paths_of(&message), ["Archive"]);

    done(&mut account, &thread, label(SystemLabel::Inbox, true)).await;
    assert!(account.thread(thread.as_str()).places.is_in_inbox);
}

#[tokio::test]
async fn labels_by_copying_into_the_folder_and_unlabels_without_losing_mail() {
    let mut account = icloud(&[("b", "INBOX"), ("c", "Receipts")]).await;
    let (kept, kept_thread) = account.ids("b");
    let (filed, filed_thread) = account.ids("c");
    let receipts = user_label_id("Receipts");

    done(&mut account, &kept_thread, label(receipts.clone(), true)).await;
    assert!(account.server.has_call("copy INBOX -> Receipts"));
    assert_eq!(account.paths_of(&kept), ["INBOX", "Receipts"]);

    // Another copy remains, so the folder copy is simply removed.
    done(&mut account, &kept_thread, label(receipts.clone(), false)).await;
    assert_eq!(account.paths_of(&kept), ["INBOX"]);

    // The only copy moves to Archive instead of disappearing.
    done(&mut account, &filed_thread, label(receipts, false)).await;
    assert_eq!(account.paths_of(&filed), ["Archive"]);
}

// A server's "All" is a view: what it shows of the message is the folder's own copy. Counted as
// another copy, it would let the label's removal delete the only one there is.
#[tokio::test]
async fn archives_a_folders_only_copy_though_the_servers_all_view_shows_it_too() {
    let mailboxes = [ICLOUD_MAILBOXES, &[special("virtual/All", "\\All")]].concat();
    let mut account = Account::generic(&mailboxes, &["IDLE"]);
    account
        .server
        .deliver("Receipts", generic_message("viewed"));
    account
        .server
        .deliver("virtual/All", generic_message("viewed"));
    account.sync_fully().await;
    let (message, thread) = account.ids("viewed");

    let unlabel = label(user_label_id("Receipts"), false);
    done(&mut account, &thread, unlabel).await;

    assert!(account.server.has_call("move Receipts -> Archive"));
    assert!(!account.server.has_call("expunge Receipts"));
    assert_eq!(account.paths_of(&message), ["Archive"]);
}

#[tokio::test]
async fn archives_a_folders_copy_when_the_only_other_copy_is_in_trash() {
    let (mut account, message, thread) =
        icloud_message("e", &["Receipts", "Deleted Messages"]).await;

    let unlabel = label(user_label_id("Receipts"), false);
    done(&mut account, &thread, unlabel).await;

    assert!(!account.server.has_call("expunge Receipts"));
    assert_eq!(account.paths_of(&message), ["Archive", "Deleted Messages"]);
}

#[tokio::test]
async fn archives_duplicate_copies_in_one_folder_rather_than_deleting_both() {
    let (mut account, message, thread) = icloud_message("f", &["Receipts", "Receipts"]).await;

    let unlabel = label(user_label_id("Receipts"), false);
    done(&mut account, &thread, unlabel).await;

    assert!(!account.server.has_call("expunge Receipts"));
    assert_eq!(account.paths_of(&message), ["Archive", "Archive"]);
}

#[tokio::test]
async fn moves_only_archives_copies_back_to_the_inbox() {
    let (mut account, message, thread) = icloud_message("g", &["Receipts"]).await;

    let refused = account.act(&thread, label(SystemLabel::Inbox, true)).await;

    assert_eq!(ending(&refused), "protocol");
    assert!(account.server.calls_starting("move").is_empty());
    assert_eq!(account.paths_of(&message), ["Receipts"]);
}

#[tokio::test]
async fn reports_spam_but_leaves_the_users_reply_in_sent_then_brings_it_back() {
    let mut account = Account::icloud_without_condstore();
    account.server.deliver("INBOX", generic_message("h"));
    account
        .server
        .deliver("Sent Messages", generic_reply("i", "h"));
    account.sync_fully().await;
    let (received, thread) = account.ids("h");
    let (reply, reply_thread) = account.ids("i");
    assert_eq!(reply_thread, thread);

    done(&mut account, &thread, ThreadAction::MoveToSpam).await;
    assert_eq!(account.paths_of(&received), ["Junk"]);
    assert_eq!(account.paths_of(&reply), ["Sent Messages"]);
    let places = account.thread(thread.as_str()).places;
    assert!(places.is_in_spam && !places.is_in_inbox);

    done(&mut account, &thread, ThreadAction::MoveToInbox).await;
    assert_eq!(account.paths_of(&received), ["INBOX"]);
    assert_eq!(account.paths_of(&reply), ["Sent Messages"]);
}

#[tokio::test]
async fn refuses_to_report_a_conversation_of_only_the_users_own_mail() {
    let (mut account, message, thread) = icloud_message("j", &["Sent Messages"]).await;

    let refused = account.act(&thread, ThreadAction::MoveToSpam).await;

    assert_eq!(ending(&refused), "protocol");
    assert!(account.server.calls_starting("move").is_empty());
    assert_eq!(account.paths_of(&message), ["Sent Messages"]);
}

#[tokio::test]
async fn puts_the_users_reply_back_in_sent_when_trash_is_undone() {
    let mut account = Account::icloud_without_condstore();
    account.server.deliver("INBOX", generic_message("k"));
    account
        .server
        .deliver("Sent Messages", generic_reply("l", "k"));
    account.sync_fully().await;
    let (received, thread) = account.ids("k");
    let (reply, _) = account.ids("l");

    done(&mut account, &thread, ThreadAction::Trash).await;
    assert_eq!(account.paths_of(&received), ["Deleted Messages"]);
    assert_eq!(account.paths_of(&reply), ["Deleted Messages"]);

    done(&mut account, &thread, ThreadAction::MoveToInbox).await;
    assert_eq!(account.paths_of(&received), ["INBOX"]);
    assert_eq!(account.paths_of(&reply), ["Sent Messages"]);
}

/// Takes a message's copies to Trash or Spam, then undoes it. Returns where the first left them
/// and where the second did.
async fn there_and_back(
    account: &mut Account,
    message: &MessageId,
    thread: &ThreadId,
    away: ThreadAction,
) -> (Vec<String>, Vec<String>) {
    done(account, thread, away).await;
    let taken = account.paths_of(message);
    done(account, thread, ThreadAction::MoveToInbox).await;

    (taken, account.paths_of(message))
}

// Restored into the Inbox alike, two copies would be a duplicate there, and the folder or label
// the mail was in would be lost: mail to oneself or a list echoing a post (Inbox and Sent),
// labelled mail (Inbox and its folder), mail filed only in a folder, archived mail, sent mail.
#[tokio::test]
async fn undoing_trash_puts_each_copy_back_where_it_was() {
    let filed: [&[&'static str]; 5] = [
        &["INBOX", "Sent Messages"],
        &["INBOX", "Receipts"],
        &["Receipts"],
        &["Archive"],
        &["Sent Messages"],
    ];

    for paths in filed {
        let (mut account, message, thread) = icloud_message("n", paths).await;

        let (trashed, restored) =
            there_and_back(&mut account, &message, &thread, ThreadAction::Trash).await;

        assert_eq!(trashed, vec!["Deleted Messages"; paths.len()], "{paths:?}");
        assert_eq!(restored, paths, "{paths:?}");
        let places = account.thread(thread.as_str()).places;
        assert!(!places.is_in_trash, "{paths:?}");
        assert_eq!(places.is_in_inbox, paths.contains(&"INBOX"), "{paths:?}");
    }
}

#[tokio::test]
async fn undoing_report_spam_puts_each_copy_back_where_it_was() {
    let filed: [&[&'static str]; 2] = [&["INBOX", "Receipts"], &["Archive"]];

    for paths in filed {
        let (mut account, message, thread) = icloud_message("x", paths).await;

        let (reported, restored) =
            there_and_back(&mut account, &message, &thread, ThreadAction::MoveToSpam).await;

        assert_eq!(reported, vec!["Junk"; paths.len()], "{paths:?}");
        assert_eq!(restored, paths, "{paths:?}");
        assert!(
            !account.thread(thread.as_str()).places.is_in_spam,
            "{paths:?}"
        );
    }
}

#[tokio::test]
async fn restores_mail_trashed_out_of_spam_to_the_inbox_never_back_to_spam() {
    let (mut account, message, thread) = icloud_message("v", &["Junk"]).await;

    let (_, restored) = there_and_back(&mut account, &message, &thread, ThreadAction::Trash).await;

    assert_eq!(restored, ["INBOX"]);
}

// The same mail delivered twice, with one copy deleted, or filed as spam, elsewhere. The action
// takes the Inbox copy, and its Undo must bring back that one alone: restoring both would put two
// copies in the Inbox.
#[tokio::test]
async fn undo_leaves_a_copy_that_was_there_before_where_it_is() {
    let cases = [
        ("Deleted Messages", ThreadAction::Trash),
        ("Junk", ThreadAction::MoveToSpam),
    ];

    for (discarded, away) in cases {
        let (mut account, message, thread) = icloud_message("w", &[discarded, "INBOX"]).await;

        done(&mut account, &thread, away).await;
        assert_eq!(uids_of(&account, &message, discarded), [1, 2]);
        done(&mut account, &thread, ThreadAction::MoveToInbox).await;

        // The copy the action took got the higher UID, and is the one that left.
        assert_eq!(uids_of(&account, &message, discarded), [1]);
        assert_eq!(uids_of(&account, &message, "INBOX").len(), 1);
        assert_eq!(account.copies_of(&message).len(), 2);
    }
}

#[tokio::test]
async fn moves_mail_the_server_filed_as_spam_to_the_inbox() {
    // Nothing is remembered for it: Kisa never moved it.
    let (mut account, message, thread) = icloud_message("z", &["Junk"]).await;

    done(&mut account, &thread, ThreadAction::MoveToInbox).await;

    assert_eq!(account.paths_of(&message), ["INBOX"]);
}

#[tokio::test]
async fn leaves_a_copy_in_trash_alone_when_its_message_is_marked_not_spam() {
    // One copy was deleted elsewhere, the other is reported here. What Report spam took is in
    // Spam, and nothing it remembered is about Trash.
    let (mut account, message, thread) = icloud_message("ab", &["INBOX"]).await;
    done(&mut account, &thread, ThreadAction::MoveToSpam).await;
    account
        .server
        .deliver("Deleted Messages", generic_message("ab"));
    account.pass().await.expect("the pass ends");

    done(&mut account, &thread, ThreadAction::MoveToInbox).await;

    assert_eq!(account.paths_of(&message), ["Deleted Messages", "INBOX"]);
}

#[tokio::test]
async fn restores_to_the_inbox_when_the_mail_is_no_longer_where_it_was_put() {
    // Trashed here, then moved from Trash to Spam elsewhere: what was remembered names copies in
    // Trash, and none is left there.
    let (mut account, message, thread) = icloud_message("ac", &["Receipts"]).await;
    done(&mut account, &thread, ThreadAction::Trash).await;
    let uid = uids_of(&account, &message, "Deleted Messages")[0];
    account.server.move_copy("Deleted Messages", uid, "Junk");
    account.pass().await.expect("the pass ends");

    done(&mut account, &thread, ThreadAction::MoveToInbox).await;

    assert_eq!(account.paths_of(&message), ["INBOX"]);
}

#[tokio::test]
async fn restores_to_the_inbox_when_the_remembered_mailbox_is_gone() {
    let (mut account, message, thread) = icloud_message("s", &["Sent Messages"]).await;
    done(&mut account, &thread, ThreadAction::Trash).await;
    account.server.remove_mailbox("Sent Messages");
    account.pass().await.expect("the pass ends");

    done(&mut account, &thread, ThreadAction::MoveToInbox).await;

    assert_eq!(account.paths_of(&message), ["INBOX"]);
}

#[tokio::test]
async fn forgets_where_a_copy_was_once_it_is_trashed_again_from_elsewhere() {
    let (mut account, message, thread) = icloud_message("p", &["Sent Messages"]).await;
    done(&mut account, &thread, ThreadAction::Trash).await;
    // Another mail app files it in the Inbox; Kisa then trashes it from there.
    let uid = uids_of(&account, &message, "Deleted Messages")[0];
    account.server.move_copy("Deleted Messages", uid, "INBOX");
    account.pass().await.expect("the pass ends");

    let (_, restored) = there_and_back(&mut account, &message, &thread, ThreadAction::Trash).await;

    assert_eq!(restored, ["INBOX"]);
}

#[tokio::test]
async fn sets_apart_a_conversation_of_only_the_users_own_mail_for_report_spam() {
    let account = icloud(&[("q", "INBOX"), ("r", "Sent Messages")]).await;
    let (_, received) = account.ids("q");
    let (_, own) = account.ids("r");
    let uncached = thread_id("not-cached");

    let threads = [received.clone(), own.clone(), uncached.clone()];
    let parted = partition_reportable_threads(account.store.as_ref(), &account_id(), &threads)
        .await
        .expect("the cache answers");

    assert_eq!(parted.own_only, [own]);
    assert_eq!(parted.reportable, [received, uncached]);
}

// ---------------------------------------------------------------- Again, after an unknown end

/// An action whose first attempt found these copies, and did not end well.
struct Begun {
    action: ThreadAction,
    found: Found,
    known: Vec<KnownCopy>,
    messages: Vec<MessageId>,
}

impl Begun {
    /// Saved, and stopped right before the server is asked.
    async fn new(account: &mut Account, thread: &ThreadId, action: ThreadAction) -> Self {
        let threads = std::slice::from_ref(thread);
        let mut messages = messages_of(&account.scope(), threads)
            .await
            .expect("the cache is read");
        messages.dedup();
        let known: Vec<KnownCopy> = account
            .scope()
            .store
            .message_locations(&account_id(), &messages)
            .await
            .expect("the cache is read")
            .iter()
            .map(KnownCopy::from)
            .collect();
        let saved = SavedAction {
            action: &action,
            found: &Found::default(),
            known: &known,
            message_ids: &messages,
            was_begun: false,
        };
        let mut begun = None;
        let applied = apply_saved_action(&mut account.scope(), saved, |known, found| {
            begun = Some((known, found));

            async { Ok(false) }
        })
        .await
        .expect("the server lists its mailboxes");
        assert!(matches!(applied, Applied::TakenBack(_)), "{applied:?}");
        let (known, found) = begun.expect("the server was about to be asked");

        Self {
            action,
            found,
            known,
            messages,
        }
    }

    /// The server does what the first command asks, and its answer is lost.
    async fn lose_answer(account: &mut Account, thread: &ThreadId, action: ThreadAction) -> Self {
        let begun = Self::new(account, thread, action.clone()).await;
        let mut is_first = true;
        account
            .server
            .lose_answer(move |_, _| std::mem::take(&mut is_first));
        let lost = account.act(thread, action.clone()).await;
        assert_eq!(ending(&lost), "connection", "{action:?}");
        account.server.clear_hooks();

        begun
    }

    /// The first attempt, and another once a sync has read every mailbox if that one asked for it.
    async fn until_done(&self, account: &mut Account) {
        let mut applied = self.attempt(account, false).await;
        account.sync_fully().await;

        if matches!(applied, Applied::NotFoundYet(_)) {
            applied = self.attempt(account, false).await;
        }

        assert!(matches!(applied, Applied::Done(_)), "{applied:?}");
    }

    async fn again(&self, account: &mut Account) -> Applied {
        self.attempt(account, true).await
    }

    async fn attempt(&self, account: &mut Account, was_begun: bool) -> Applied {
        let saved = SavedAction {
            action: &self.action,
            found: &self.found,
            known: &self.known,
            message_ids: &self.messages,
            was_begun,
        };

        apply_saved_action(&mut account.scope(), saved, |_, _| async { Ok(true) })
            .await
            .unwrap_or_else(|error| panic!("{:?}, begun {was_begun}: {error}", self.action))
    }
}

/// The server did it, and the connection was lost before it could say so. Doing it again must leave
/// what doing it once does.
#[tokio::test]
async fn an_action_done_again_after_its_answer_was_lost_changes_nothing_more() {
    let filed = label(user_label_id("Receipts"), true);
    let taken_out = label(user_label_id("Receipts"), false);

    for (start, action) in [
        (&["INBOX"][..], filed),
        (&["INBOX", "Receipts"][..], taken_out.clone()),
        (&["Receipts"][..], taken_out),
        (&["INBOX"][..], label(SystemLabel::Inbox, false)),
        (&["Archive"][..], label(SystemLabel::Inbox, true)),
        (&["INBOX"][..], label(SystemLabel::Starred, true)),
        (&["INBOX", "Archive"][..], ThreadAction::Trash),
        (&["INBOX"][..], ThreadAction::MoveToSpam),
        (&["Junk"][..], ThreadAction::MoveToInbox),
        (&["Deleted Messages"][..], ThreadAction::DeleteForever),
    ] {
        let (mut once, message, thread) = icloud_message("again", start).await;
        done(&mut once, &thread, action.clone()).await;
        let expected = cached_copies(&once, &message);

        let (mut twice, message, thread) = icloud_message("again", start).await;
        let begun = Begun::lose_answer(&mut twice, &thread, action.clone()).await;
        begun.again(&mut twice).await;

        assert_eq!(cached_copies(&twice, &message), expected, "{action:?}");
        twice.pass().await.expect("the pass ends");
        assert_eq!(cached_copies(&twice, &message), expected, "{action:?}");
    }
}

/// An action can wait for days. What arrives in the conversation meanwhile was not acted on.
#[tokio::test]
async fn an_action_leaves_mail_that_came_after_it_was_asked_for() {
    let (mut account, message, thread) = icloud_message("first", &["INBOX"]).await;
    let messages = messages_of(&account.scope(), std::slice::from_ref(&thread))
        .await
        .expect("the cache is read");
    account
        .server
        .deliver("INBOX", generic_reply("later", "first"));
    account.sync_fully().await;
    let (later, same_thread) = account.ids("later");
    assert_eq!(same_thread, thread);

    apply_thread_action(&mut account.scope(), &messages, &ThreadAction::Trash)
        .await
        .expect("the server takes the action");

    assert_eq!(account.paths_of(&message), ["Deleted Messages"]);
    assert_eq!(account.paths_of(&later), ["INBOX"]);
}

/// Without `MOVE`, a copy is filed in the new place before it is removed from the old one.
#[tokio::test]
async fn a_copy_filed_before_the_connection_was_lost_is_not_filed_twice() {
    for (start, action, to, expected) in [
        (
            "INBOX",
            label(SystemLabel::Inbox, false),
            "Archive",
            "Archive",
        ),
        (
            "INBOX",
            ThreadAction::Trash,
            "Deleted Messages",
            "Deleted Messages",
        ),
        ("INBOX", ThreadAction::MoveToSpam, "Junk", "Junk"),
        ("Junk", ThreadAction::MoveToInbox, "INBOX", "INBOX"),
    ] {
        let (mut account, message, thread) = icloud_message("first", &[start]).await;
        let begun = Begun::new(&mut account, &thread, action.clone()).await;
        let uid = uids_of(&account, &message, start)[0];
        account.server.copy(start, uid, to);

        begun.again(&mut account).await;

        assert_eq!(account.paths_of(&message), [expected], "{action:?}");
    }
}

/// A copy that was in the new place all along is not the one that was being filed.
#[tokio::test]
async fn a_copy_that_was_there_before_does_not_count_as_filed() {
    let (mut account, message, thread) = icloud_message("first", &["INBOX", "Archive"]).await;
    let begun = Begun::new(&mut account, &thread, label(SystemLabel::Inbox, false)).await;

    begun.again(&mut account).await;

    assert_eq!(account.paths_of(&message), ["Archive", "Archive"]);
}

#[tokio::test]
async fn undo_restores_every_copy_that_an_interrupted_action_took_and_does_so_once() {
    let (mut account, message, thread) = icloud_message("first", &["INBOX", "Receipts"]).await;
    let begun = Begun::lose_answer(&mut account, &thread, ThreadAction::Trash).await;
    begun.again(&mut account).await;
    assert_eq!(
        account.paths_of(&message),
        ["Deleted Messages", "Deleted Messages"]
    );

    // The Undo is interrupted as well.
    let begun = Begun::lose_answer(&mut account, &thread, ThreadAction::MoveToInbox).await;
    begun.again(&mut account).await;

    assert_eq!(account.paths_of(&message), ["INBOX", "Receipts"]);
}

#[tokio::test]
async fn spam_reported_before_the_answer_was_lost_is_no_refusal_though_own_mail_stays() {
    let mut account = Account::gmail();
    let own = with_labels(gmail_message("801", "800"), &["\\Sent"]);
    account
        .server
        .deliver(ALL_MAIL, gmail_message("800", "800"));
    account.server.deliver(ALL_MAIL, own);
    account.sync_fully().await;
    let thread = thread_id("800");

    let begun = Begun::lose_answer(&mut account, &thread, ThreadAction::MoveToSpam).await;
    begun.again(&mut account).await;

    assert_eq!(account.paths_of(&message_id("800")), [SPAM]);
    assert_eq!(account.paths_of(&message_id("801")), [ALL_MAIL]);
}

/// The cache forgets a mailbox that was numbered afresh, and its mail with it, until it is read again.
#[tokio::test]
async fn an_action_waits_for_a_mailbox_that_was_numbered_afresh() {
    for was_begun in [false, true] {
        let (mut account, message, thread) = icloud_message("first", &["INBOX"]).await;
        let begun = Begun::new(&mut account, &thread, ThreadAction::Trash).await;
        let saved = SavedAction {
            action: &begun.action,
            found: &begun.found,
            known: &begun.known,
            message_ids: &begun.messages,
            was_begun,
        };
        account.server.reset_uid_validity("INBOX");
        account.pass().await.expect("the pass ends");

        let early = apply_saved_action(&mut account.scope(), saved, |_, _| async {
            panic!("nothing may be asked of the server yet")
        })
        .await;
        assert!(matches!(early, Ok(Applied::NotFoundYet(_))), "{early:?}");

        account.walk().await.expect("the walk ends");
        let applied =
            apply_saved_action(&mut account.scope(), saved, |_, _| async { Ok(true) }).await;
        assert!(matches!(applied, Ok(Applied::Done(_))), "{applied:?}");
        assert_eq!(account.paths_of(&message), ["Deleted Messages"]);
    }
}

/// Archiving copied the message and was cut short before it took it out of the Inbox. Then the server
/// numbered one of the two afresh, so the UIDs known from before say nothing.
#[tokio::test]
async fn an_action_cut_short_files_nothing_twice_after_a_mailbox_was_numbered_afresh() {
    for rebuilt in ["INBOX", "Archive"] {
        let (mut account, message, thread) = icloud_message("first", &["INBOX"]).await;
        let begun = Begun::new(&mut account, &thread, label(SystemLabel::Inbox, false)).await;
        let uid = uids_of(&account, &message, "INBOX")[0];
        account.server.copy("INBOX", uid, "Archive");
        account.server.reset_uid_validity(rebuilt);

        let early = begun.again(&mut account).await;
        assert!(matches!(early, Applied::NotFoundYet(_)), "{rebuilt}");
        account.sync_fully().await;
        begun.again(&mut account).await;

        assert_eq!(account.paths_of(&message), ["Archive"], "{rebuilt}");
    }
}

/// The copy that was in Archive all along is not the one archiving put there.
#[tokio::test]
async fn a_copy_from_before_is_not_taken_for_a_filed_one_after_it_was_numbered_afresh() {
    let (mut account, message, thread) = icloud_message("first", &["INBOX", "Archive"]).await;
    let begun = Begun::new(&mut account, &thread, label(SystemLabel::Inbox, false)).await;
    account.server.reset_uid_validity("Archive");
    account.sync_fully().await;

    begun.again(&mut account).await;

    assert_eq!(account.paths_of(&message), ["Archive", "Archive"]);
}

/// Another app moves the message right before Kisa asks. The server passes over a UID that is gone
/// without a word.
#[tokio::test]
async fn an_action_reaches_a_message_that_something_else_moved_first() {
    for (action, paths) in [
        (ThreadAction::Trash, &["Deleted Messages"][..]),
        (label(SystemLabel::Starred, true), &["Archive"]),
        (
            label(user_label_id("Receipts"), true),
            &["Archive", "Receipts"],
        ),
    ] {
        let (mut account, message, thread) = icloud_message("first", &["INBOX"]).await;
        let begun = Begun::new(&mut account, &thread, action.clone()).await;
        let uid = uids_of(&account, &message, "INBOX")[0];
        account.server.move_copy("INBOX", uid, "Archive");
        let saved = SavedAction {
            action: &begun.action,
            found: &begun.found,
            known: &begun.known,
            message_ids: &begun.messages,
            was_begun: false,
        };

        let applied =
            apply_saved_action(&mut account.scope(), saved, |_, _| async { Ok(true) }).await;

        assert!(matches!(applied, Ok(Applied::Done(_))), "{applied:?}");
        assert_eq!(account.paths_of(&message), paths, "{action:?}");
        let copies = account
            .scope()
            .store
            .message_locations(&account_id(), &begun.messages)
            .await
            .expect("the cache is read");
        assert_eq!(
            copies[0].label_ids.contains(&SystemLabel::Starred.into()),
            action == label(SystemLabel::Starred, true)
        );
    }
}

/// Another client made the folder and moved the message there after the user acted.
#[tokio::test]
async fn mail_moved_to_an_unknown_folder_is_not_taken_for_done() {
    let (mut account, message, thread) = icloud_message("first", &["INBOX"]).await;
    let begun = Begun::new(&mut account, &thread, ThreadAction::Trash).await;
    let uid = uids_of(&account, &message, "INBOX")[0];
    account.server.add_mailbox("External");
    account.server.move_copy("INBOX", uid, "External");
    begun.until_done(&mut account).await;
    assert_eq!(account.paths_of(&message), ["Deleted Messages"]);
}

#[tokio::test]
async fn mail_moved_to_a_folder_numbered_afresh_is_not_taken_for_done() {
    let (mut account, message, thread) = icloud_message("first", &["INBOX"]).await;
    let begun = Begun::new(&mut account, &thread, ThreadAction::Trash).await;
    let uid = uids_of(&account, &message, "INBOX")[0];
    account.server.move_copy("INBOX", uid, "Receipts");
    account.server.reset_uid_validity("Receipts");
    begun.until_done(&mut account).await;
    assert_eq!(account.paths_of(&message), ["Deleted Messages"]);
}

/// It did not store how the mailboxes were numbered.
#[tokio::test]
async fn a_change_begun_by_the_version_before_makes_no_second_copy() {
    let (mut account, message, thread) = icloud_message("first", &["INBOX"]).await;
    let mut begun = Begun::new(&mut account, &thread, label(SystemLabel::Inbox, false)).await;
    begun.found = Found::default();
    let uid = uids_of(&account, &message, "INBOX")[0];
    account.server.copy("INBOX", uid, "Archive");
    account.server.reset_uid_validity("Archive");
    let applied = begun.again(&mut account).await;
    account.sync_fully().await;
    if matches!(applied, Applied::NotFoundYet(_)) {
        begun.again(&mut account).await;
    }
    assert_eq!(account.paths_of(&message), ["Archive"]);
}

#[tokio::test]
async fn returning_archived_mail_leaves_the_copy_archived_before() {
    let (mut account, message, thread) = icloud_message("first", &["INBOX", "Archive"]).await;
    done(&mut account, &thread, label(SystemLabel::Inbox, false)).await;
    done(&mut account, &thread, label(SystemLabel::Inbox, true)).await;
    assert_eq!(account.paths_of(&message), ["Archive", "INBOX"]);
}

#[tokio::test]
async fn returning_mail_again_leaves_the_copy_deleted_before() {
    let (mut account, message, thread) =
        icloud_message("first", &["INBOX", "Deleted Messages"]).await;
    done(&mut account, &thread, ThreadAction::Trash).await;
    let begun = Begun::new(&mut account, &thread, ThreadAction::MoveToInbox).await;
    done(&mut account, &thread, ThreadAction::MoveToInbox).await;
    assert_eq!(account.paths_of(&message), ["Deleted Messages", "INBOX"]);
    begun.again(&mut account).await;
    assert_eq!(account.paths_of(&message), ["Deleted Messages", "INBOX"]);
}

#[tokio::test]
async fn taking_a_label_off_again_keeps_every_copy() {
    let (mut account, message, thread) = icloud_message("first", &["Receipts", "Receipts"]).await;
    let begun = Begun::new(
        &mut account,
        &thread,
        label(user_label_id("Receipts"), false),
    )
    .await;
    let uid = uids_of(&account, &message, "Receipts")[0];
    account.server.copy("Receipts", uid, "Archive");
    begun.again(&mut account).await;
    account.sync_fully().await;
    assert_eq!(account.paths_of(&message), ["Archive", "Archive"]);
}

#[tokio::test]
async fn a_label_is_not_taken_for_removed_when_its_folder_was_numbered_afresh() {
    let (mut account, message, thread) = icloud_message("first", &["Receipts"]).await;
    let begun = Begun::new(
        &mut account,
        &thread,
        label(user_label_id("Receipts"), false),
    )
    .await;
    account.server.reset_uid_validity("Receipts");
    begun.until_done(&mut account).await;
    assert_eq!(account.paths_of(&message), ["Archive"]);
}
