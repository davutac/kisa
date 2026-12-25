//! Proves that a staged database opens, and makes it fit to be this app's.

use std::path::Path;

use jiff::Timestamp;
use kisa_contracts::{AccountId, SealError, Sealer};
use kisa_db::rusqlite::{self, Connection, OptionalExtension, Transaction, params};
use kisa_db::{DatabaseKey, PageCache, apply_migrations, open_encrypted};
use kisa_secrets::SignIn;
use tokio_util::sync::CancellationToken;

/// How many steps of SQLite's machine run between two looks at whether to stop.
const STEPS_BETWEEN_CHECKS: i32 = 10_000;

/// What an account has in place of a sign-in this app cannot open. No sealed sign-in is empty, so
/// it reads as one that is unreadable, which is what asks the user to sign in again.
const NO_SIGN_IN: &[u8] = &[];

#[derive(Debug, thiserror::Error)]
pub(crate) enum PrepareError {
    /// It did not open with its key, or it is no database Kisa can use.
    #[error("the database cannot be imported: {0}")]
    Refused(String),
    /// Nothing is known against the database. Trying again may work.
    #[error("the import could not be finished now")]
    Unavailable,
}

impl From<rusqlite::Error> for PrepareError {
    /// Only this crate's own fixed statements run here, and only the code is kept: SQLite's words
    /// can name the file.
    fn from(error: rusqlite::Error) -> Self {
        Self::Refused(match error.sqlite_error() {
            Some(error) => rusqlite::ffi::code_to_str(error.extended_code).into(),
            None => "unexpected data".into(),
        })
    }
}

/// Opens the staged copy at `database`, brings its schema up to date, and folds its log into the
/// file, so that the file alone is the whole database. Blocks for as long as a migration of a
/// whole mailbox takes, unless `stop` ends it.
pub(crate) fn prepare_database(
    database: &Path,
    key: &DatabaseKey,
    sealer: &dyn Sealer,
    stop: &CancellationToken,
) -> Result<(), PrepareError> {
    let mut connection = open_encrypted(database, key, PageCache::Writer)
        .map_err(|_| PrepareError::Refused("it does not open".into()))?;
    let stop = stop.clone();
    connection.progress_handler(STEPS_BETWEEN_CHECKS, Some(move || stop.is_cancelled()))?;

    // An empty file opens with any key, and migrating it would make an empty mailbox of it.
    if !has_accounts_table(&connection)? {
        return Err(PrepareError::Refused("it is not Kisa's".into()));
    }

    // A database from before the mail engine fails here: its migration history predates the
    // baseline, so it never replaces the current one.
    apply_migrations(&mut connection)
        .map_err(|_| PrepareError::Refused("its schema cannot be brought up to date".into()))?;

    let transaction = connection.transaction()?;
    hold_scheduled_mail(&transaction, Timestamp::now().as_millisecond())?;
    // The app this database came from still has these and makes them, or has made them since. Made
    // here too, they would undo what the user did later.
    transaction.execute("DELETE FROM mail_changes", [])?;
    drop_unreadable_sign_ins(&transaction, sealer)?;
    transaction.commit()?;

    fold_in_log(&connection)?;
    connection
        .close()
        .map_err(|(_, error)| PrepareError::from(error))
}

fn has_accounts_table(connection: &Connection) -> rusqlite::Result<bool> {
    connection
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'mail_accounts'",
            [],
            |_| Ok(()),
        )
        .optional()
        .map(|found| found.is_some())
}

/// The app this database came from still has the same mail scheduled and may send it, or have sent
/// it since. Here each such message waits for the user, as one whose delivery is not known does:
/// sending it takes a confirmation that it may be a duplicate. Being unannounced, it is also
/// brought to the user's attention once.
fn hold_scheduled_mail(transaction: &Transaction<'_>, now: i64) -> rusqlite::Result<()> {
    transaction.execute(
        "UPDATE scheduled_messages
         SET status = 'attention', attention_reason = 'outcome-unknown', attempt_id = NULL,
           next_attempt_at = NULL, notification_claim_id = NULL, notification_claimed_at = NULL,
           notified_at = NULL, is_on_its_way = false, revision = revision + 1, updated_at = ?1
         WHERE status NOT IN ('attention', 'sent')",
        [now],
    )?;

    Ok(())
}

/// Sign-ins sealed by another app or on another computer never open here. One this app sealed,
/// in a database it made itself, stays.
fn drop_unreadable_sign_ins(
    transaction: &Transaction<'_>,
    sealer: &dyn Sealer,
) -> Result<(), PrepareError> {
    let sign_ins: Vec<(String, Vec<u8>)> = transaction
        .prepare("SELECT account_id, credentials FROM mail_accounts")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;

    for (account_id, sealed) in sign_ins {
        let opened = match AccountId::new(account_id.as_str()) {
            Ok(id) => SignIn::open(sealer, &id, &sealed).map(drop),
            Err(_) => Err(SealError::Unreadable),
        };

        match opened {
            Ok(()) => {}
            // A store that is only locked now says nothing about the sign-in.
            Err(SealError::Unavailable) => return Err(PrepareError::Unavailable),
            Err(SealError::Unreadable) => {
                transaction.execute(
                    "UPDATE mail_accounts SET credentials = ?2 WHERE account_id = ?1",
                    params![account_id, NO_SIGN_IN],
                )?;
            }
        }
    }

    Ok(())
}

/// The log is deleted next, so all of it has to be in the file.
fn fold_in_log(connection: &Connection) -> Result<(), PrepareError> {
    let is_busy: bool =
        connection.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))?;

    if is_busy {
        return Err(PrepareError::Refused("its log is in use".into()));
    }

    Ok(())
}
