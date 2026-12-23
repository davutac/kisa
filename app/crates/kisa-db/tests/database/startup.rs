use std::sync::mpsc;

use kisa_db::{
    DatabaseErrorReason, DatabaseKey, Db, DbOptions, Lane, MIGRATIONS, StoreErrorReason,
};

use crate::support::{dummy_key, number, open, rows, start, test_file, write_ahead_log};

const WHAT: &str = "Could not run the test job";

#[tokio::test]
async fn creates_the_folder_and_a_migrated_database() {
    let file = test_file();
    let path = file.path.with_file_name("database").join("mail.sqlite");

    let db = Db::open(DbOptions::new(&path), dummy_key()).unwrap();
    let migrated = db
        .read(WHAT, |connection| {
            connection.query_row("SELECT count(*) FROM __drizzle_migrations", [], |row| {
                row.get::<_, i64>(0)
            })
        })
        .await;

    assert_eq!(migrated, Ok(MIGRATIONS.len() as i64));
    db.close().await.unwrap();
}

#[test]
fn closes_the_database_and_changes_nothing_when_a_migration_fails() {
    let file = test_file();
    let earlier = open(&file.path);
    // The baseline creates this table, some way into its statements.
    earlier
        .execute_batch("CREATE TABLE mail_threads (mine TEXT)")
        .unwrap();
    let before = rows(&earlier, "SELECT * FROM sqlite_master");
    earlier.close().unwrap();

    let error = Db::open(DbOptions::new(&file.path), dummy_key()).unwrap_err();
    assert_eq!(error.reason, DatabaseErrorReason::Migrate);

    // SQLite removes the log only when the last connection closes.
    assert!(!write_ahead_log(&file.path).exists());
    assert_eq!(
        rows(&open(&file.path), "SELECT * FROM sqlite_master"),
        before
    );
}

#[test]
fn reports_a_folder_that_cannot_be_created_and_a_wrong_key() {
    let file = test_file();
    std::fs::write(&file.path, "").unwrap();
    let inside_a_file = file.path.join("database/mail.sqlite");
    let error = Db::open(DbOptions::new(inside_a_file), dummy_key()).unwrap_err();
    assert_eq!(error.reason, DatabaseErrorReason::CreateDirectory);

    open(&file.path)
        .execute_batch("CREATE TABLE examples (value TEXT)")
        .unwrap();
    let other = DatabaseKey::from_bytes(&[9; 32]).unwrap();
    let error = Db::open(DbOptions::new(&file.path), other).unwrap_err();
    assert_eq!(error.reason, DatabaseErrorReason::Open);
}

#[tokio::test]
async fn closing_finishes_accepted_work_and_folds_the_log_away() {
    let file = test_file();
    let db = Db::open(DbOptions::new(&file.path), dummy_key()).unwrap();
    let (release, blocked) = mpsc::channel::<()>();
    let mut running = Box::pin(db.write(Lane::Foreground, WHAT, move |_, _| {
        blocked.recv().unwrap();
        Ok(())
    }));
    let mut waiting = Box::pin(db.write(Lane::Background, WHAT, |transaction, _| {
        transaction.execute("INSERT INTO test (id) VALUES (7)", [])
    }));
    assert!(start(running.as_mut()).is_pending());
    assert!(start(waiting.as_mut()).is_pending());

    let mut closing = Box::pin(db.close());
    assert!(start(closing.as_mut()).is_pending());
    let refused = db.write(Lane::Foreground, WHAT, |_, _| Ok(())).await;
    assert_eq!(refused.unwrap_err().reason, StoreErrorReason::Closed);
    assert!(db.read(WHAT, |_| Ok(())).await.is_err());

    release.send(()).unwrap();
    closing.await.unwrap();
    running.await.unwrap();
    waiting.await.unwrap();
    db.close().await.unwrap();

    assert!(!write_ahead_log(&file.path).exists());
    assert_eq!(number(&open(&file.path), "SELECT id FROM test"), 7);
}
