//! Files written by the Electron app's own database package, 0.2.4.

use std::fs;
use std::path::{Path, PathBuf};

use kisa_db::rusqlite::Connection;
use kisa_db::{Db, DbOptions, Lane, MIGRATIONS, apply_migrations_from};
use serde::Deserialize;

use crate::support::{
    check_search_index, dummy_key, insert_message, matches, number, open, rows, test_file, texts,
    write_ahead_log,
};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

/// A database Node left four migrations into the schema, as a crash would: one
/// message in the file and one only in its log.
fn copy_older_database(path: &Path) {
    let source = fixtures().join("older.sqlite");
    fs::copy(&source, path).unwrap();
    fs::copy(write_ahead_log(&source), write_ahead_log(path)).unwrap();
}

#[derive(Debug, PartialEq, Deserialize)]
struct Record {
    id: i64,
    hash: String,
    created_at: i64,
    name: String,
    created_at_type: String,
}

#[derive(Debug, PartialEq, Deserialize)]
struct SchemaObject {
    #[serde(rename = "type")]
    kind: String,
    name: String,
    tbl_name: String,
    sql: Option<String>,
}

#[derive(Debug, PartialEq, Deserialize)]
struct Description {
    migrations: Vec<Record>,
    schema: Vec<SchemaObject>,
}

fn describe(connection: &Connection) -> Description {
    let migrations = connection
        .prepare(
            "SELECT id, hash, created_at, name, typeof(created_at)
             FROM __drizzle_migrations ORDER BY id",
        )
        .unwrap()
        .query_map([], |row| {
            Ok(Record {
                id: row.get(0)?,
                hash: row.get(1)?,
                created_at: row.get(2)?,
                name: row.get(3)?,
                created_at_type: row.get(4)?,
            })
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();

    let schema = connection
        .prepare("SELECT type, name, tbl_name, sql FROM sqlite_master ORDER BY type, name")
        .unwrap()
        .query_map([], |row| {
            Ok(SchemaObject {
                kind: row.get(0)?,
                name: row.get(1)?,
                tbl_name: row.get(2)?,
                sql: row.get(3)?,
            })
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();

    Description { migrations, schema }
}

/// How many migrations the Electron app has. Those that followed are Kisa's own.
const FROM_NODE: usize = 12;

fn node_description() -> Description {
    serde_json::from_slice(&fs::read(fixtures().join("current.json")).unwrap()).unwrap()
}

#[test]
fn a_new_database_has_the_schema_and_records_drizzle_writes() {
    let file = test_file();
    let mut connection = open(&file.path);
    apply_migrations_from(&mut connection, &MIGRATIONS[..FROM_NODE]).unwrap();

    assert_eq!(describe(&connection), node_description());
}

#[test]
fn opens_and_searches_what_node_left_after_a_crash() {
    let file = test_file();
    copy_older_database(&file.path);
    let connection = open(&file.path);

    assert_eq!(number(&connection, "SELECT count(*) FROM mail_messages"), 2);
    assert_eq!(matches(&connection, "\"quart\"*"), ["checkpointed"]);
    assert_eq!(matches(&connection, "cafe"), ["in-log"]);
    assert_eq!(texts(&connection, "PRAGMA integrity_check"), ["ok"]);
    check_search_index(&connection);
}

#[test]
fn the_message_in_the_log_is_only_there() {
    let file = test_file();
    fs::copy(fixtures().join("older.sqlite"), &file.path).unwrap();

    assert_eq!(matches(&open(&file.path), "cafe"), Vec::<String>::new());
}

#[tokio::test]
async fn migrates_what_node_left_and_keeps_its_mail() {
    let file = test_file();
    copy_older_database(&file.path);
    let query = "SELECT rowid, account_id, message_id, subject, body_text, body_html,
                 label_ids, received_at, snippet FROM mail_messages ORDER BY rowid";
    let connection = open(&file.path);
    let before = rows(&connection, query);
    let applied_by_node = rows(&connection, "SELECT * FROM __drizzle_migrations");
    assert_eq!(applied_by_node.len(), 4);
    drop(connection);

    let db = Db::open(DbOptions::new(&file.path), dummy_key()).unwrap();
    db.write(Lane::Foreground, "Could not insert", |transaction, _| {
        insert_message(transaction, "from-rust", "Written by Rust", "");
        Ok(())
    })
    .await
    .unwrap();
    db.close().await.unwrap();

    let migrated = open(&file.path);
    let after = rows(&migrated, query);
    assert_eq!(after[..2], before);
    assert_eq!(after.len(), 3);
    assert_eq!(
        rows(&migrated, "SELECT * FROM __drizzle_migrations")[..4],
        applied_by_node
    );
    assert_eq!(
        describe(&migrated).migrations[..FROM_NODE],
        node_description().migrations
    );
    assert_eq!(matches(&migrated, "\"quart\"*"), ["checkpointed"]);
    assert_eq!(matches(&migrated, "cafe"), ["in-log"]);
    assert_eq!(matches(&migrated, "rust"), ["from-rust"]);
    assert_eq!(texts(&migrated, "PRAGMA integrity_check"), ["ok"]);
    check_search_index(&migrated);
}
