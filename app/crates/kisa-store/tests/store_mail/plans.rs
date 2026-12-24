//! Query plans of the store's lookups and updates by message. Each of these once read every copy
//! or message in the account to find a handful, which no test of results notices: the answers were
//! right, only thousands of times slower. SQLite plans without statistics here, so an almost empty
//! database plans as a full one does.

// SQLite is asked which statements the store prepared, which only its C interface can tell.
#![allow(unsafe_code)]

use std::ffi::CStr;

use kisa_db::rusqlite::{self, Connection, ffi};
use kisa_mail::ids::{MessageId, SystemLabel};
use kisa_mail::store::{
    BodyCandidateQuery, DialectKind, LocationChange, MailStore, MailboxProgress,
};
use kisa_store::store::SqliteMailStore;

use crate::support::database::TestDb;
use crate::support::fake_server::strings;
use crate::support::harness::{ALL_MAIL, account_id, message_id, thread_id};

/// The statements this connection holds prepared. The store prepares everything it runs through
/// the connection's cache, so after an operation they are all here.
fn prepared(connection: &Connection) -> Vec<String> {
    let mut found = Vec::new();
    let mut statement = std::ptr::null_mut();

    loop {
        // SAFETY: the connection is borrowed, and so open, for the whole call. `statement` is null
        // or one SQLite gave for this connection, and nothing finalizes any in between.
        statement = unsafe { ffi::sqlite3_next_stmt(connection.handle(), statement) };

        if statement.is_null() {
            return found;
        }

        // SAFETY: a prepared statement's text lives as long as it does, and is copied at once.
        let sql = unsafe { CStr::from_ptr(ffi::sqlite3_sql(statement)) };
        found.push(sql.to_str().expect("our SQL is UTF-8").to_owned());
    }
}

/// The plan of each statement, one line per step.
fn plans(connection: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut steps = Vec::new();

    for sql in prepared(connection) {
        let keyword = sql.split_whitespace().next().unwrap_or_default();

        if matches!(keyword, "SELECT" | "WITH" | "INSERT" | "UPDATE" | "DELETE") {
            let mut statement = connection.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
            // Parameters stay unbound: a plan does not depend on them.
            let mut rows = statement.raw_query();

            while let Some(row) = rows.next()? {
                steps.push(row.get("detail")?);
            }
        }
    }

    Ok(steps)
}

struct Planned {
    database: TestDb,
    store: SqliteMailStore,
}

impl Planned {
    fn new() -> Self {
        let database = TestDb::open();
        database.insert_account(&account_id(), DialectKind::Gmail);
        database.execute(
            r#"INSERT INTO mail_messages (account_id, bcc_addresses, cc_addresses, from_address,
                 is_draft, is_starred, is_unread, label_ids, message_id, received_at, size,
                 subject, thread_id, to_addresses, updated_at)
               VALUES ('test@example.com', '[]', '[]', 'a@example.com', 0, 0, 0, '["INBOX"]', '1',
                 1700000000000, 10, 'Subject', 't1', '[]', 0);
               INSERT INTO mail_message_locations (account_id, flags, label_ids, mailbox_path,
                 message_id, uid, uid_validity, updated_at)
               VALUES ('test@example.com', '["\\Seen"]', '["INBOX"]', '[Gmail]/All Mail', '1', 1,
                 '1', 0);"#,
        );
        database.write(|transaction| {
            transaction.flush_prepared_statement_cache();

            Ok(())
        });

        Self {
            store: database.store(),
            database,
        }
    }

    /// The plans of everything the store has run.
    fn steps(&self) -> Vec<String> {
        let mut steps = self.database.read(plans);
        steps.append(&mut self.database.write(|transaction| plans(transaction)));
        assert!(!steps.is_empty(), "the store ran statements");

        steps
    }
}

/// The steps that read a mail table by its account or mailbox alone, or all of it.
fn whole_account_reads(steps: &[String]) -> Vec<&str> {
    // What a scan may read whole: a list the statement was given, or rows it already chose.
    let is_own_list = |step: &str| {
        ["changed", "json_each", "queued", "CONSTANT ROW"]
            .iter()
            .any(|list| step.starts_with(&format!("SCAN {list}")))
            || step.contains("VIRTUAL TABLE")
    };

    steps
        .iter()
        .map(String::as_str)
        .filter(|step| {
            step.ends_with("(account_id=?)")
                || step.ends_with("(account_id=? AND mailbox_path=?)")
                || (step.starts_with("SCAN ") && !is_own_list(step))
        })
        .collect()
}

#[tokio::test]
async fn finds_pending_bodies_without_reading_every_copy() {
    let planned = Planned::new();
    let account_id = account_id();
    let pending = |received_after, message_ids: Option<Vec<MessageId>>| {
        planned.store.body_candidates(
            &account_id,
            BodyCandidateQuery {
                limit: 25,
                message_ids,
                received_after,
            },
        )
    };
    assert_eq!(pending(None, None).await.expect("a read").len(), 1);
    pending(Some(0), None).await.expect("a read");
    let queue = planned.steps();
    let named = pending(None, Some(vec![message_id("1")]))
        .await
        .expect("a read");
    let thread = planned
        .store
        .thread_body_candidates(&account_id, &thread_id("t1"))
        .await
        .expect("a read");
    let steps = planned.steps();

    assert_eq!((named.len(), thread.len()), (1, 1));
    assert_eq!(whole_account_reads(&steps), Vec::<&str>::new());
    // Newest first from the queue's own index, so the limit ends the walk.
    let is_queue = |step: &&String| step.contains("mail_messages_body_queue_idx");
    assert_eq!(queue.iter().filter(is_queue).count(), 1, "{queue:?}");
    // Messages that are named are looked up, never searched for in the queue.
    assert_eq!(steps.iter().filter(is_queue).count(), 1, "{steps:?}");
}

#[tokio::test]
async fn finds_a_conversations_copies_without_reading_every_copy() {
    let planned = Planned::new();

    let found = planned
        .store
        .thread_locations(&account_id(), &[thread_id("t1")])
        .await
        .expect("a read");

    assert_eq!(found.len(), 1);
    assert_eq!(whole_account_reads(&planned.steps()), Vec::<&str>::new());
}

// Runs for every account each time the engine starts.
#[tokio::test]
async fn finds_conversations_to_list_again_from_what_trash_and_spam_hold() {
    let planned = Planned::new();

    planned
        .store
        .relist_hidden(&account_id())
        .await
        .expect("a write");

    let steps = planned.steps();
    // Two reads are of a whole something, and both are small: the account's mailboxes, to find
    // Trash and Spam, and the copies those two hold. A message's other copies are then reached by
    // its id.
    assert_eq!(
        whole_account_reads(&steps),
        [
            "SEARCH mail_mailboxes USING INDEX sqlite_autoindex_mail_mailboxes_1 (account_id=?)",
            "SEARCH mail_message_locations USING INDEX \
             sqlite_autoindex_mail_message_locations_1 (account_id=? AND mailbox_path=?)",
        ]
    );
    let all = steps.join("\n");
    assert!(all.contains("SEARCH other EXISTS USING INDEX mail_message_locations_message_idx"));
    assert!(all.contains("mail_threads_trash_idx"));
    assert!(all.contains("mail_threads_spam_idx"));
}

async fn report(planned: &Planned, change: LocationChange) {
    planned
        .store
        .apply_location_changes(
            &account_id(),
            ALL_MAIL,
            vec![change],
            MailboxProgress::default(),
        )
        .await
        .expect("a write");
}

#[tokio::test]
async fn updates_changed_copies_and_their_messages_by_key() {
    let planned = Planned::new();

    report(
        &planned,
        LocationChange {
            flags: Vec::new(),
            label_ids: vec![SystemLabel::Inbox.into(), SystemLabel::Unread.into()],
            modseq: Some(2),
            uid: 1,
        },
    )
    .await;

    let steps = planned.steps();
    assert!(steps.iter().any(|step| step.contains("uid=?")));
    assert!(steps.iter().any(|step| step.contains("message_id=?")));
    assert_eq!(whole_account_reads(&steps), Vec::<&str>::new());
}

#[tokio::test]
async fn records_a_new_mod_sequence_by_key() {
    let planned = Planned::new();

    report(
        &planned,
        LocationChange {
            flags: strings(&["\\Seen"]),
            label_ids: vec![SystemLabel::Inbox.into()],
            modseq: Some(3),
            uid: 1,
        },
    )
    .await;

    assert_eq!(whole_account_reads(&planned.steps()), Vec::<&str>::new());
}

#[tokio::test]
async fn removes_copies_and_recomputes_their_messages_by_key() {
    let planned = Planned::new();

    planned
        .store
        .remove_locations(&account_id(), ALL_MAIL, vec![1])
        .await
        .expect("a write");
    planned
        .store
        .remove_messages_without_copies(&account_id(), vec![message_id("1")])
        .await
        .expect("a write");

    assert_eq!(whole_account_reads(&planned.steps()), Vec::<&str>::new());
}
