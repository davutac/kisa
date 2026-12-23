//! How SQLite carries out the reads that a large mailbox makes slow when it chooses badly.

use kisa_db::apply_migrations;
use rusqlite::{Connection, Params};

pub(crate) fn database() -> Connection {
    let mut connection = Connection::open_in_memory().expect("a database in memory");
    apply_migrations(&mut connection).expect("the migrations apply");

    connection
}

/// The steps of a statement's plan.
pub(crate) fn plan(connection: &Connection, sql: &str, params: impl Params) -> Vec<String> {
    connection
        .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
        .and_then(|mut plan| plan.query_map(params, |row| row.get(3))?.collect())
        .expect("the statement is planned")
}

/// Whether a step reads every message or conversation, or all of an account's.
pub(crate) fn reads_whole_mailbox(step: &str) -> bool {
    let table = step
        .strip_prefix("SCAN ")
        .and_then(|scanned| scanned.split(' ').next());

    matches!(table, Some("m" | "t" | "message_thread")) || step.ends_with("(account_id=?)")
}
