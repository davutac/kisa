//! Runs one job on a connection. Threads and inline mode share this, so tests
//! exercise the transaction rules the app runs with.

use std::panic::{AssertUnwindSafe, catch_unwind};

use rusqlite::{Connection, Transaction, TransactionBehavior};

use crate::error::{StoreError, StoreErrorReason};

/// One job is one transaction: it commits when the job succeeds and is rolled
/// back when it fails or panics.
pub(crate) fn run_write<T>(
    connection: &mut Connection,
    what: &'static str,
    job: impl FnOnce(&Transaction<'_>) -> rusqlite::Result<T>,
) -> Result<T, StoreError> {
    guarded(connection, what, |connection| {
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let value = job(&transaction)?;
        transaction.commit()?;

        Ok(value)
    })
}

/// [`run_write`], but on the disk itself when it returns, not only with the
/// system: a power cut cannot take it back. The log is flushed as a whole, so
/// the writes before it are safe as well.
pub(crate) fn run_durable_write<T>(
    connection: &mut Connection,
    what: &'static str,
    job: impl FnOnce(&Transaction<'_>) -> rusqlite::Result<T>,
) -> Result<T, StoreError> {
    let sync = |connection: &mut Connection, level: &str| {
        guarded(connection, what, |connection| {
            connection.pragma_update(None, "synchronous", level)
        })
    };

    // Not allowed inside a transaction, so set around it.
    sync(connection, "FULL")?;
    let written = run_write(connection, what, job);
    // The write stands whether or not this works. If not, later ones are only slower.
    let _ = sync(connection, "NORMAL");

    written
}

/// A read runs in a transaction too: the writer commits on another thread, and
/// without one the statements of a single job could each see a different
/// mailbox. SQLite takes the snapshot at the first statement, so a job always
/// sees every write acknowledged before it began. Rolling back afterwards
/// releases the snapshot whatever the job left open.
pub(crate) fn run_read<T>(
    connection: &mut Connection,
    what: &'static str,
    job: impl FnOnce(&Connection) -> rusqlite::Result<T>,
) -> Result<T, StoreError> {
    guarded(connection, what, |connection| {
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Deferred)?;
        let value = job(&transaction)?;
        transaction.rollback()?;

        Ok(value)
    })
}

/// In one process a panic in one job must not take the store down for all.
fn guarded<T>(
    connection: &mut Connection,
    what: &'static str,
    run: impl FnOnce(&mut Connection) -> rusqlite::Result<T>,
) -> Result<T, StoreError> {
    // Unwinding drops the transaction, which rolls it back, so the connection
    // is as good as new afterwards.
    let result = match catch_unwind(AssertUnwindSafe(|| run(connection))) {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(StoreError::from_sqlite(what, &error)),
        Err(_) => Err(StoreError::new(what, StoreErrorReason::Panicked)),
    };

    if let Err(error) = &result {
        tracing::warn!(what, reason = %error.reason, "database job failed");
    }

    result
}
