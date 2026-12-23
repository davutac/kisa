//! Counts everyone an account's mail names, a stretch of the mailbox at a time.
//!
//! In one statement this takes seconds on a large mailbox, during which the reading connection
//! could answer nothing else. Between stretches, list pages and searches get their turn.

use std::cmp::Ordering;
use std::collections::HashMap;

use kisa_contracts::{AccountId, SenderSuggestion};
use kisa_db::{Db, StoreError};
use rusqlite::{Connection, OptionalExtension, params};

use super::MAX_CORRESPONDENTS_PER_ACCOUNT;
use super::snapshot::Snapshot;
use crate::sql::{Id, Json, query_all, to_json};

/// How many row ids one stretch covers.
const STRETCH: i64 = 5_000;

/// People by address with its ASCII letters in lower case, as SQLite's `lower` folds it.
type Tally = HashMap<String, Person>;

struct Person {
    address: String,
    count: u32,
    name: String,
}

struct SeenMessage {
    account_id: AccountId,
    from_address: String,
    from_name: String,
    recipients: [Vec<String>; 3],
}

pub(super) async fn load_snapshots(
    db: &Db,
    what: &'static str,
    account_ids: &[AccountId],
) -> Result<HashMap<AccountId, Snapshot>, StoreError> {
    let accounts = to_json(account_ids);
    let mut tallies: HashMap<AccountId, Tally> = account_ids
        .iter()
        .map(|account_id| (account_id.clone(), Tally::new()))
        .collect();
    let mut after = i64::MIN;

    loop {
        let accounts = accounts.clone();
        let stretch = db
            .read(what, move |connection| {
                read_stretch(connection, &accounts, after)
            })
            .await?;

        let Some((end, messages)) = stretch else {
            break;
        };

        for message in messages {
            if let Some(tally) = tallies.get_mut(&message.account_id) {
                count(tally, message);
            }
        }

        after = end;
    }

    Ok(tallies
        .into_iter()
        .map(|(account_id, tally)| (account_id, to_snapshot(tally)))
        .collect())
}

/// The messages outside Spam in the next stretch of row ids, and where it ended. `None` when no
/// row is left.
fn read_stretch(
    connection: &Connection,
    accounts: &str,
    after: i64,
) -> rusqlite::Result<Option<(i64, Vec<SeenMessage>)>> {
    // Deleted mail leaves gaps, so a stretch starts at the next row there is.
    let first: Option<i64> = connection
        .prepare_cached("SELECT rowid FROM mail_messages WHERE rowid > ?1 ORDER BY rowid LIMIT 1")?
        .query_row([after], |row| row.get(0))
        .optional()?;

    let Some(first) = first else {
        return Ok(None);
    };

    let end = first.saturating_add(STRETCH - 1);
    let messages = query_all(
        connection,
        "SELECT m.account_id, m.from_address, coalesce(m.from_name, ''), m.to_addresses,
                m.cc_addresses, m.bcc_addresses
         FROM mail_messages m NOT INDEXED
         WHERE m.rowid BETWEEN ?1 AND ?2
           AND m.account_id IN (SELECT value FROM json_each(?3))
           AND NOT EXISTS (
             SELECT 1 FROM mail_threads t
             WHERE t.account_id = m.account_id
               AND t.thread_id = m.thread_id
               AND t.is_in_spam = 1
           )",
        params![first, end, accounts],
        |row| {
            let Id(account_id) = row.get(0)?;
            let Json(to) = row.get(3)?;
            let Json(cc) = row.get(4)?;
            let Json(bcc) = row.get(5)?;

            Ok(SeenMessage {
                account_id,
                from_address: row.get(1)?,
                from_name: row.get(2)?,
                recipients: [to, cc, bcc],
            })
        },
    )?;

    Ok(Some((end, messages)))
}

fn count(tally: &mut Tally, message: SeenMessage) {
    let recipients = message
        .recipients
        .into_iter()
        .flatten()
        .map(|address| (address, String::new()));

    for (address, name) in
        std::iter::once((message.from_address, message.from_name)).chain(recipients)
    {
        if address.trim_matches(' ').is_empty() {
            continue;
        }

        match tally.get_mut(&address.to_ascii_lowercase()) {
            Some(person) => {
                person.count = person.count.saturating_add(1);

                // Of several names, the last in byte order, with the address as written beside it.
                if name > person.name {
                    person.address = address;
                    person.name = name;
                }
            }
            None => {
                let person = Person {
                    address,
                    count: 1,
                    name,
                };
                tally.insert(person.address.to_ascii_lowercase(), person);
            }
        }
    }
}

/// The most mailed, up to the limit.
fn to_snapshot(tally: Tally) -> Snapshot {
    let mut people: Vec<Person> = tally.into_values().collect();
    people.sort_unstable_by(compare);
    people.truncate(MAX_CORRESPONDENTS_PER_ACCOUNT);

    Snapshot::new(people.into_iter().map(|person| SenderSuggestion {
        address: person.address,
        message_count: person.count,
        name: (!person.name.is_empty()).then_some(person.name),
    }))
}

fn compare(left: &Person, right: &Person) -> Ordering {
    right
        .count
        .cmp(&left.count)
        .then_with(|| left.address.cmp(&right.address))
}
