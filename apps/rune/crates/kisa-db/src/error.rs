use std::fmt;

use rusqlite::ffi;

/// The startup step that failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatabaseErrorReason {
    CreateDirectory,
    Open,
    Migrate,
}

impl fmt::Display for DatabaseErrorReason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::CreateDirectory => "create-directory",
            Self::Open => "open",
            Self::Migrate => "migrate",
        })
    }
}

/// Why the database did not start. Only this crate's own fixed statements have
/// run by then, and SQLite names tables and columns in their errors, never
/// values, so the cause's own words are safe to show.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("Database startup failed during {reason}: {cause}")]
pub struct DatabaseError {
    pub reason: DatabaseErrorReason,
    pub cause: String,
}

impl DatabaseError {
    pub(crate) fn new(reason: DatabaseErrorReason, cause: impl fmt::Display) -> Self {
        Self {
            reason,
            cause: cause.to_string(),
        }
    }
}

/// Why a job failed, without SQLite's message: that can quote what was being
/// written or searched for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreErrorReason {
    /// SQLite's extended result code.
    Sqlite(i32),
    /// The statement and its values or columns did not fit together.
    Mismatch,
    /// The job panicked. Its transaction was rolled back.
    Panicked,
    /// The database was closed before the job ran.
    Closed,
}

impl fmt::Display for StoreErrorReason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sqlite(code) => write!(formatter, "{} ({code})", ffi::code_to_str(*code)),
            Self::Mismatch => formatter.write_str("statement and data do not match"),
            Self::Panicked => formatter.write_str("the job panicked"),
            Self::Closed => formatter.write_str("the database is closed"),
        }
    }
}

/// A failed job. It shows `what`, the fixed sentence its caller chose, such as
/// "Could not load updated mail".
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{what}")]
pub struct StoreError {
    pub what: &'static str,
    pub reason: StoreErrorReason,
}

impl StoreError {
    pub(crate) fn new(what: &'static str, reason: StoreErrorReason) -> Self {
        Self { what, reason }
    }

    pub(crate) fn from_sqlite(what: &'static str, error: &rusqlite::Error) -> Self {
        let reason = match error {
            rusqlite::Error::SqliteFailure(error, _)
            | rusqlite::Error::SqlInputError { error, .. } => {
                StoreErrorReason::Sqlite(error.extended_code)
            }
            _ => StoreErrorReason::Mismatch,
        };

        Self::new(what, reason)
    }
}
