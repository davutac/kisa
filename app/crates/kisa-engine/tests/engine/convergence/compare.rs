//! The sides held against each other: what a server has, read from the server itself, what the
//! cache has, and what the UI was told.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use futures::FutureExt;
use kisa_contracts::{AccountId, KisaEvent, ThreadKey, ThreadListChange, ThreadSummary};
use kisa_mail::ids::{Uid, user_label_path};
use kisa_mail::session::{FetchFields, ImapMailbox};
use kisa_mail::store::DialectKind;
use kisa_store::reads::read_thread_summaries;

use crate::support::{World, key, key_of};

/// What a copy is, wherever it is written down.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Copy {
    flags: BTreeSet<String>,
    labels: BTreeSet<String>,
    message: String,
    /// Who the mail was sent to, by its own words.
    owner: String,
    thread: String,
    uid_validity: String,
}

type Copies = BTreeMap<(String, Uid), Copy>;

fn rows<const N: usize>(
    world: &World,
    account_id: &AccountId,
    sql: &'static str,
) -> Vec<[String; N]> {
    let account_id = account_id.clone();

    world
        .db
        .read("Could not read back", move |connection| {
            connection
                .prepare(sql)?
                .query_map([account_id.as_str()], |row| {
                    let mut values = [const { String::new() }; N];

                    for (index, value) in values.iter_mut().enumerate() {
                        *value = row.get(index)?;
                    }

                    Ok(values)
                })?
                .collect()
        })
        .now_or_never()
        .expect("jobs run at once")
        .expect("the read succeeds")
}

fn strings(json: &str) -> BTreeSet<String> {
    serde_json::from_str(json).expect("stored JSON")
}

/// The owner a subject or a snippet names.
fn owner(text: &str) -> String {
    text.rsplit(' ').next().unwrap_or_default().to_owned()
}

fn server_copies(
    world: &World,
    account_id: &AccountId,
    dialect: DialectKind,
) -> (BTreeSet<String>, Copies) {
    let held = world.server(account_id).snapshot(&FetchFields {
        flags: true,
        ..dialect.skeleton_fields()
    });
    let mailboxes: Vec<ImapMailbox> = held.iter().map(|held| held.mailbox.clone()).collect();
    let read: BTreeSet<String> = dialect
        .synced_mailboxes(&mailboxes)
        .into_iter()
        .map(|mailbox| mailbox.path.clone())
        .collect();
    let mut copies = Copies::new();

    for held in held.iter().filter(|held| read.contains(&held.mailbox.path)) {
        for message in &held.messages {
            let identity = dialect.identify(message).expect("mail with an identity");
            let subject = message
                .envelope
                .as_ref()
                .and_then(|envelope| envelope.subject.clone());
            copies.insert(
                (held.mailbox.path.clone(), message.uid),
                Copy {
                    flags: message.flags.iter().cloned().collect(),
                    labels: dialect
                        .location_labels(message, &held.mailbox)
                        .into_iter()
                        .map(String::from)
                        .collect(),
                    message: identity.message_id.into(),
                    owner: owner(&subject.unwrap_or_default()),
                    thread: identity.thread_id.into(),
                    uid_validity: held.uid_validity.to_string(),
                },
            );
        }
    }

    (
        mailboxes.into_iter().map(|mailbox| mailbox.path).collect(),
        copies,
    )
}

fn cached_copies(world: &World, account_id: &AccountId) -> Copies {
    rows::<8>(
        world,
        account_id,
        "SELECT copy.mailbox_path, cast(copy.uid AS TEXT), copy.flags, copy.label_ids,
                copy.message_id, coalesce(message.subject, 'nobody'),
                coalesce(message.thread_id, 'no cached message'), copy.uid_validity
         FROM mail_message_locations AS copy
         LEFT JOIN mail_messages AS message
           ON message.account_id = copy.account_id AND message.message_id = copy.message_id
         WHERE copy.account_id = ?1",
    )
    .into_iter()
    .map(
        |[
            path,
            uid,
            flags,
            labels,
            message,
            subject,
            thread,
            uid_validity,
        ]| {
            (
                (path, uid.parse().expect("a UID")),
                Copy {
                    flags: strings(&flags),
                    labels: strings(&labels),
                    message,
                    owner: owner(&subject),
                    thread,
                    uid_validity,
                },
            )
        },
    )
    .collect()
}

/// Where an account's cache differs from its server, a line each. Labels that name no mailbox the
/// server lists are left out on both sides: see the same comparison in kisa-mail's own tests.
pub fn with_server(world: &World, account_id: &AccountId, dialect: DialectKind) -> Vec<String> {
    let (paths, mut server) = server_copies(world, account_id, dialect);
    let mut cache = cached_copies(world, account_id);
    let mut lines = Vec::new();

    for copy in server.values_mut().chain(cache.values_mut()) {
        copy.labels
            .retain(|label| user_label_path(label).is_none_or(|path| paths.contains(path)));
    }

    for place in server.keys().chain(cache.keys()).collect::<BTreeSet<_>>() {
        if server.get(place) != cache.get(place) {
            lines.push(format!(
                "{account_id} {place:?}\n    server: {:?}\n    cache:  {:?}",
                server.get(place),
                cache.get(place)
            ));
        }
    }

    // Text is downloaded apart from the rest, so it is checked apart.
    for [message, state, snippet] in rows::<3>(
        world,
        account_id,
        "SELECT message_id, body_state, snippet FROM mail_messages WHERE account_id = ?1",
    ) {
        if state != "ready" || owner(&snippet) != account_id.as_str() {
            lines.push(format!(
                "{account_id}: message {message} is {state}: {snippet}"
            ));
        }

        if !cache.values().any(|copy| copy.message == message) {
            lines.push(format!("{account_id}: message {message} has no copy"));
        }
    }

    lines
}

pub fn cached_threads(world: &World, account_id: &AccountId) -> Vec<ThreadKey> {
    rows::<1>(
        world,
        account_id,
        "SELECT thread_id FROM mail_threads WHERE account_id = ?1 ORDER BY thread_id",
    )
    .into_iter()
    .map(|[thread_id]| key(account_id, &thread_id))
    .collect()
}

/// A row as the lists draw it. Its label names are left out: when a label is renamed, the UI is
/// told of that and not of each conversation.
fn drawn(thread: &ThreadSummary) -> (bool, u32, i64, String, String, Vec<String>) {
    let mut places = thread.places.clone();
    places.retain(|place| ["inbox", "sent", "spam", "trash"].contains(&place.as_str()));

    (
        thread.is_unread,
        thread.message_count,
        thread.latest_at,
        thread.subject.clone(),
        thread.snippet.clone(),
        places,
    )
}

/// What the UI shows, put together the way it does: the cache as it was when Kisa started, and
/// every change it was told of since.
#[derive(Default)]
pub struct Ui {
    heard: usize,
    shown: HashMap<ThreadKey, ThreadSummary>,
}

async fn cached_summary(world: &World, key: &ThreadKey) -> Option<ThreadSummary> {
    read_thread_summaries(
        &world.db,
        &key.account_id,
        std::slice::from_ref(&key.thread_id),
    )
    .await
    .expect("the read succeeds")
    .pop()
}

impl Ui {
    /// Starts over from the cache, as a window that opens does.
    pub async fn open(world: &World, accounts: impl IntoIterator<Item = &AccountId>) -> Self {
        let mut shown = HashMap::new();
        let heard = world.app.events.count();

        for key in accounts
            .into_iter()
            .flat_map(|id| cached_threads(world, id))
        {
            let summary = cached_summary(world, &key).await.expect("it is cached");
            shown.insert(key, summary);
        }

        Self { heard, shown }
    }

    pub fn hear(&mut self, world: &World) {
        for event in world.app.events.all().into_iter().skip(self.heard) {
            self.heard += 1;

            let KisaEvent::ThreadListUpdated { changes } = event else {
                continue;
            };

            for change in changes {
                match change {
                    ThreadListChange::Remove(key) => self.shown.remove(&key),
                    ThreadListChange::Upsert(thread) => self.shown.insert(key_of(&thread), thread),
                };
            }
        }
    }

    /// Drops the rows of an account that is disconnected.
    pub fn drop_account(&mut self, world: &World, account_id: &AccountId) {
        self.hear(world);
        self.shown.retain(|key, _| key.account_id != *account_id);
    }

    /// Conversations it shows otherwise than the cache has them, a line each.
    pub async fn differences(&mut self, world: &World, account_id: &AccountId) -> Vec<String> {
        self.hear(world);
        let mut keys = cached_threads(world, account_id);
        keys.extend(
            self.shown
                .keys()
                .filter(|key| key.account_id == *account_id)
                .cloned(),
        );
        keys.sort_by(|one, other| one.thread_id.cmp(&other.thread_id));
        keys.dedup();
        let mut lines = Vec::new();

        for key in keys {
            let shown = self.shown.get(&key).map(drawn);
            let cached = cached_summary(world, &key).await.as_ref().map(drawn);

            if shown != cached {
                lines.push(format!(
                    "{key:?}\n    shown:  {shown:?}\n    cached: {cached:?}"
                ));
            }
        }

        lines
    }
}
