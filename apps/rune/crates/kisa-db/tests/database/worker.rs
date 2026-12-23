use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kisa_db::rusqlite::{Connection, Transaction};
use kisa_db::{Db, DbOptions, Lane, Mode, StoreError, StoreErrorReason};

use crate::support::{TestFile, dummy_key, number, start, test_file};

const WHAT: &str = "Could not run the test job";

fn open(mode: Mode) -> (Db, TestFile) {
    let file = test_file();
    crate::support::open(&file.path)
        .execute_batch("CREATE TABLE examples (id TEXT PRIMARY KEY)")
        .unwrap();
    let mut options = DbOptions::new(&file.path);
    options.mode = mode;
    options.clock = Arc::new(|| 1_234);

    (Db::open(options, dummy_key()).unwrap(), file)
}

fn insert(transaction: &Transaction<'_>, id: &str) -> kisa_db::rusqlite::Result<usize> {
    transaction.execute("INSERT INTO examples (id) VALUES (?1)", [id])
}

fn count(connection: &Connection) -> i64 {
    number(connection, "SELECT count(*) FROM examples")
}

async fn read_count(db: &Db) -> i64 {
    db.read(WHAT, |connection| Ok(count(connection)))
        .await
        .unwrap()
}

/// A write that is running until the sender is used, holding up the writer.
async fn block_writer(db: &Db) -> (mpsc::Sender<()>, tokio::task::JoinHandle<()>) {
    let (release, blocked) = mpsc::channel();
    let (started, running) = tokio::sync::oneshot::channel();
    let db = db.clone();
    let task = tokio::spawn(async move {
        db.write(Lane::Foreground, WHAT, move |transaction, _| {
            insert(transaction, "blocker")?;
            started.send(()).unwrap();
            blocked.recv().unwrap();
            Ok(())
        })
        .await
        .unwrap();
    });
    running.await.unwrap();

    (release, task)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_read_sees_every_write_acknowledged_before_it() {
    let (db, _file) = open(Mode::Threads);

    // Reads that are already going when each write lands, so the reader is
    // never idle and has every chance to hold on to an old snapshot.
    let busy = tokio::spawn({
        let db = db.clone();
        async move { while read_count(&db).await < 500 {} }
    });

    for expected in 1..=500 {
        db.write(Lane::Foreground, WHAT, move |transaction, _| {
            insert(transaction, &expected.to_string())
        })
        .await
        .unwrap();

        assert_eq!(read_count(&db).await, expected);
    }

    busy.await.unwrap();
    db.close().await.unwrap();
}

#[tokio::test]
async fn a_read_does_not_wait_for_a_write_and_sees_none_of_it() {
    let (db, _file) = open(Mode::Threads);
    let (release, blocker) = block_writer(&db).await;

    // The write has inserted its row and cannot finish until released.
    assert_eq!(read_count(&db).await, 0);

    release.send(()).unwrap();
    blocker.await.unwrap();
    assert_eq!(read_count(&db).await, 1);
}

#[tokio::test]
async fn one_read_sees_one_moment_while_writes_land() {
    let (db, _file) = open(Mode::Threads);
    let (go_on, paused) = mpsc::channel::<()>();
    let (counted, first) = tokio::sync::oneshot::channel();
    let reading = tokio::spawn({
        let db = db.clone();
        async move {
            db.read(WHAT, move |connection| {
                let before = count(connection);
                counted.send(()).unwrap();
                paused.recv().unwrap();
                Ok((before, count(connection)))
            })
            .await
        }
    });
    first.await.unwrap();

    db.write(Lane::Foreground, WHAT, |transaction, _| {
        insert(transaction, "between")
    })
    .await
    .unwrap();
    go_on.send(()).unwrap();

    assert_eq!(reading.await.unwrap(), Ok((0, 0)));
    assert_eq!(read_count(&db).await, 1);
}

#[tokio::test]
async fn foreground_goes_first_but_never_starves_background() {
    let (db, _file) = open(Mode::Threads);
    let (release, blocker) = block_writer(&db).await;
    let order = Arc::new(Mutex::new(Vec::new()));
    let mut waiting = Vec::new();

    for (lane, name, jobs) in [(Lane::Background, 'b', 3), (Lane::Foreground, 'f', 10)] {
        for _ in 0..jobs {
            let order = Arc::clone(&order);
            let db = db.clone();
            let mut job = Box::pin(async move {
                db.write(lane, WHAT, move |_, _| {
                    order.lock().unwrap().push(name);
                    Ok(())
                })
                .await
            });
            assert!(start(job.as_mut()).is_pending());
            waiting.push(job);
        }
    }

    release.send(()).unwrap();
    blocker.await.unwrap();
    for job in waiting {
        job.await.unwrap();
    }

    let order: String = order.lock().unwrap().iter().collect();
    assert_eq!(order, "ffffffffbffbb");
}

#[tokio::test]
async fn an_abandoned_job_is_skipped_before_it_starts_and_finished_after() {
    let (db, _file) = open(Mode::Threads);
    let (release, blocked) = mpsc::channel::<()>();
    let (started, running) = tokio::sync::oneshot::channel();
    let mut going = Box::pin(db.write(Lane::Foreground, WHAT, move |transaction, _| {
        started.send(()).unwrap();
        blocked.recv().unwrap();
        insert(transaction, "started")
    }));
    assert!(start(going.as_mut()).is_pending());
    running.await.unwrap();
    let mut queued = Box::pin(db.write(Lane::Foreground, WHAT, |transaction, _| {
        insert(transaction, "never started")
    }));
    assert!(start(queued.as_mut()).is_pending());

    drop(queued);
    drop(going);
    release.send(()).unwrap();
    // Runs after both, so whatever they did is done.
    let ids = db
        .write(Lane::Foreground, WHAT, |transaction, _| {
            Ok(crate::support::texts(
                transaction,
                "SELECT id FROM examples",
            ))
        })
        .await;

    assert_eq!(ids, Ok(vec!["started".to_owned()]));
}

#[tokio::test]
async fn a_failed_or_panicking_job_leaves_nothing_and_the_store_goes_on() {
    for mode in [Mode::Threads, Mode::Inline] {
        let (db, _file) = open(mode);

        let failed = db
            .write(Lane::Foreground, WHAT, |transaction, _| {
                insert(transaction, "twice")?;
                insert(transaction, "twice")
            })
            .await
            .unwrap_err();
        assert!(
            failed.reason.to_string().contains("constraint"),
            "{failed:?}"
        );

        let panicked: Result<(), _> = db
            .write(Lane::Foreground, WHAT, |transaction, _| {
                insert(transaction, "lost")?;
                panic!("on purpose")
            })
            .await;
        assert_eq!(panicked.unwrap_err().reason, StoreErrorReason::Panicked);

        let panicked: Result<(), _> = db
            .read(WHAT, |connection| {
                count(connection);
                panic!("on purpose")
            })
            .await;
        assert_eq!(panicked.unwrap_err().reason, StoreErrorReason::Panicked);

        db.write(Lane::Foreground, WHAT, |transaction, now| {
            assert_eq!(now, 1_234);
            insert(transaction, "kept")
        })
        .await
        .unwrap();
        assert_eq!(read_count(&db).await, 1);
        db.close().await.unwrap();
        assert!(db.read(WHAT, |_| Ok(())).await.is_err());
    }
}

#[tokio::test]
async fn the_reading_connection_cannot_write() {
    let (db, _file) = open(Mode::Threads);

    let refused = db
        .read(WHAT, |connection| {
            connection.execute("INSERT INTO examples (id) VALUES ('x')", [])
        })
        .await;

    assert!(refused.is_err());
    assert_eq!(read_count(&db).await, 0);
}

#[tokio::test]
async fn errors_never_quote_mail_or_searches() {
    let (db, _file) = open(Mode::Threads);
    let shown = |error: StoreError| format!("{error} {error:?} {}", error.reason);

    // SQLite's own message for a broken search repeats part of it.
    let search: Result<Vec<String>, _> = db
        .read(WHAT, |connection| {
            connection
                .prepare(
                    "SELECT subject FROM mail_messages_fts WHERE mail_messages_fts MATCH 'confidential:x'",
                )?
                .query_map([], |row| row.get(0))?
                .collect()
        })
        .await;
    let column = db
        .read(WHAT, |connection| {
            connection.query_row("SELECT 'confidential'", [], |row| row.get::<_, i64>(0))
        })
        .await;
    let syntax = db
        .read(WHAT, |connection| {
            connection.query_row("SELECT 'confidential' FROM", [], |_| Ok(()))
        })
        .await;

    for error in [
        search.unwrap_err(),
        column.unwrap_err(),
        syntax.unwrap_err(),
    ] {
        assert_eq!(error.to_string(), WHAT);
        assert!(!shown(error).contains("confidential"));
    }
}

#[tokio::test(start_paused = true)]
async fn inline_jobs_do_not_let_a_paused_clock_run_ahead() {
    let (db, _file) = open(Mode::Inline);
    let before = tokio::time::Instant::now();

    tokio::select! {
        biased;
        () = tokio::time::sleep(Duration::from_millis(1)) => panic!("the timer fired early"),
        written = db.write(Lane::Background, WHAT, |transaction, _| insert(transaction, "a")) => {
            written.unwrap();
        }
    }

    assert_eq!(read_count(&db).await, 1);
    assert_eq!(before.elapsed(), Duration::ZERO);
}

#[tokio::test]
async fn a_durable_write_waits_for_the_disk_and_the_next_one_does_not() {
    let (db, _file) = open(Mode::Threads);
    let level = |transaction: &Transaction<'_>, _: i64| {
        transaction.query_row("PRAGMA synchronous", [], |row| row.get::<_, i64>(0))
    };

    let durable = db.write_durably(Lane::Foreground, WHAT, level).await;
    let ordinary = db.write(Lane::Foreground, WHAT, level).await;

    assert_eq!((durable.unwrap(), ordinary.unwrap()), (2, 1));
    db.close().await.unwrap();
}
