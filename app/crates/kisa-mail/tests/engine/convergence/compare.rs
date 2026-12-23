//! The two sides, held against each other: what the server has, read from the server, and what the
//! cache has.

use std::collections::{BTreeMap, BTreeSet};

use kisa_mail::ids::{MessageId, Uid, user_label_path};
use kisa_mail::session::{FetchFields, ImapMailbox};
use kisa_mail::store::DialectKind;

use crate::support::harness::{Account, account_id};

/// What a copy is, wherever it is written down.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copy {
    pub flags: BTreeSet<String>,
    pub labels: BTreeSet<String>,
    pub message: String,
    pub thread: String,
    pub uid_validity: u64,
}

pub type Copies = BTreeMap<(String, Uid), Copy>;

/// The mailboxes of a server the dialect reads.
pub fn read_mailboxes(account: &Account, mailboxes: &[ImapMailbox]) -> BTreeSet<String> {
    account
        .dialect
        .synced_mailboxes(mailboxes)
        .into_iter()
        .map(|mailbox| mailbox.path.clone())
        .collect()
}

/// Every copy the server holds in a mailbox the dialect reads.
pub fn server_copies(account: &Account) -> Copies {
    let held = account.server.snapshot(&FetchFields {
        flags: true,
        ..account.dialect.skeleton_fields()
    });
    let mailboxes: Vec<ImapMailbox> = held.iter().map(|held| held.mailbox.clone()).collect();
    let read = read_mailboxes(account, &mailboxes);
    let mut copies = Copies::new();

    for held in held.iter().filter(|held| read.contains(&held.mailbox.path)) {
        for message in &held.messages {
            let identity = account
                .dialect
                .identify(message)
                .expect("the tests deliver mail with an identity");
            let labels = account.dialect.location_labels(message, &held.mailbox);
            copies.insert(
                (held.mailbox.path.clone(), message.uid),
                Copy {
                    flags: message.flags.iter().cloned().collect(),
                    labels: labels.into_iter().map(String::from).collect(),
                    message: identity.message_id.into(),
                    thread: identity.thread_id.into(),
                    uid_validity: held.uid_validity,
                },
            );
        }
    }

    copies
}

pub fn cached_copies(account: &Account) -> Copies {
    account
        .store
        .copies(&account_id())
        .into_iter()
        .map(|copy| {
            let location = copy.location;
            let message = account.message(location.message_id.as_str());

            (
                (copy.path, location.uid),
                Copy {
                    flags: location.flags.into_iter().collect(),
                    labels: location.label_ids.into_iter().map(String::from).collect(),
                    thread: message.map_or_else(
                        || "no cached message".to_owned(),
                        |message| message.metadata.thread_id.into(),
                    ),
                    message: location.message_id.into(),
                    uid_validity: copy.uid_validity,
                },
            )
        })
        .collect()
}

/// Where the cache differs from the server, a line each: mailboxes, then copies, then the cache's
/// own messages, each of which must have a copy.
///
/// On Gmail, labels naming no mailbox the server lists are left out of it, on both sides:
///
/// - In the cache there can be one, as in the TypeScript engine. Gmail reports neither the renaming
///   nor the deletion of a label as a change to its messages, so a label is taken off cached copies
///   when it leaves the catalog. One renamed elsewhere, read with a copy that changed meanwhile,
///   and deleted before the next pass was never in the catalog, so it stays on that copy, naming
///   no label the account has, until the copy next changes.
/// - On the server there can be one because it is the fake: a label Kisa adds just after it was
///   renamed elsewhere is stored under the old name, where Gmail would make the label.
pub fn against_server(account: &Account) -> Vec<String> {
    let snapshot = account.server.snapshot(&FetchFields::default());
    let mailboxes: Vec<ImapMailbox> = snapshot.into_iter().map(|held| held.mailbox).collect();
    let read = read_mailboxes(account, &mailboxes);
    let on_server: BTreeSet<_> = mailboxes
        .into_iter()
        .map(|mailbox| (read.contains(&mailbox.path), mailbox.path))
        .collect();
    let in_cache: BTreeSet<_> = account
        .store
        .mailboxes(&account_id())
        .into_iter()
        .map(|record| (record.synced, record.path))
        .collect();
    let mut lines = Vec::new();

    for (read, path) in on_server.symmetric_difference(&in_cache) {
        lines.push(format!("mailbox {path} (read: {read}) is on one side only"));
    }

    let (mut server, mut cache) = (server_copies(account), cached_copies(account));

    if account.dialect == DialectKind::Gmail {
        let listed: BTreeSet<&String> = on_server.iter().map(|(_, path)| path).collect();

        for copy in server.values_mut().chain(cache.values_mut()) {
            copy.labels.retain(|label| {
                user_label_path(label).is_none_or(|path| listed.contains(&path.to_owned()))
            });
        }
    }

    let places: BTreeSet<_> = server.keys().chain(cache.keys()).collect();

    for place in places {
        if server.get(place) != cache.get(place) {
            lines.push(format!(
                "{place:?}\n    server: {:?}\n    cache:  {:?}",
                server.get(place),
                cache.get(place)
            ));
        }
    }

    let with_copies: BTreeSet<MessageId> = account
        .store
        .copies(&account_id())
        .into_iter()
        .map(|copy| copy.location.message_id)
        .collect();

    for message in account.store.messages(&account_id()) {
        let id = message.metadata.message_id;

        if !with_copies.contains(&id) {
            lines.push(format!("message {} has no copy", id.as_str()));
        }
    }

    lines
}
