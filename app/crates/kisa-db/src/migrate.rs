//! The migrations, run and recorded as Drizzle does, which the Electron app used.
//!
//! Databases that app wrote are still opened, and going back to it must stay
//! possible: each side has to agree on what has run. Never change a file that has
//! shipped, since its hash is recorded.

use jiff::Timestamp;
use jiff::tz::TimeZone;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use sha2::{Digest, Sha256};

const STATEMENT_BREAK: &str = "--> statement-breakpoint";

/// Drizzle's own text, spacing included: SQLite stores it in the schema.
const CREATE_TABLE: &str = "CREATE TABLE IF NOT EXISTS \"__drizzle_migrations\" (
\t\t\t\t\tid INTEGER PRIMARY KEY,
\t\t\t\t\thash text NOT NULL,
\t\t\t\t\tcreated_at numeric,
\t\t\t\t\tname text,
\t\t\t\t\tapplied_at TEXT
\t\t\t\t)";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Migration {
    /// The file's name, which starts with its UTC time as 14 digits.
    pub name: &'static str,
    pub sql: &'static str,
}

macro_rules! migrations {
    ($($name:literal),+ $(,)?) => {
        &[$(Migration {
            name: $name,
            sql: include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/migrations/",
                $name,
                ".sql"
            )),
        }),+]
    };
}

/// Every migration, in the order they run.
pub const MIGRATIONS: &[Migration] = migrations![
    "20261121231100_baseline",
    "20261122102513_drop_oauth_columns",
    "20261122123610_flag_cursor",
    "20261122205708_reset_generic_bodies",
    "20261122234058_mail_messages_bodies_last",
    "20261122234142_mail_sender_and_unread_indexes",
    "20261123101349_mail_inline_images",
    "20261123102951_mail_inline_images_used_at",
    "20261124083947_mail_mailboxes_label_cursor",
    "20261210141251_rich_email_signatures",
    "20261217181056_mail_thread_otp_message",
    "20261217202640_mail_body_codes",
    "20261225140000_ai_may_read_mailbox",
    "20261225180000_writing_styles",
    "20261225200000_mail_changes",
    "20261225210000_messages_on_their_way",
    "20261225220000_what_a_change_found",
    "20261226003000_ai_summary_instructions",
];

#[derive(Debug, thiserror::Error)]
pub enum MigrateError {
    #[error("{0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("{0} applied migrations match none of this app's")]
    Unmatched(usize),
    #[error("The migration name {0} does not start with a time")]
    Name(&'static str),
}

impl Migration {
    fn hash(&self) -> String {
        Sha256::digest(self.sql.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    /// The name's time in UTC milliseconds, Drizzle's `created_at`.
    fn created_at(&self) -> Result<i64, MigrateError> {
        let digits = |from: usize, to: usize| -> Option<i16> {
            self.name.get(from..to).and_then(|text| text.parse().ok())
        };
        let small = |from: usize| digits(from, from + 2).and_then(|value| i8::try_from(value).ok());

        let time = || {
            let day = jiff::civil::Date::new(digits(0, 4)?, small(4)?, small(6)?).ok()?;
            let time = jiff::civil::Time::new(small(8)?, small(10)?, small(12)?, 0).ok()?;

            TimeZone::UTC.to_timestamp(day.to_datetime(time)).ok()
        };

        time()
            .map(|time| time.as_millisecond())
            .ok_or(MigrateError::Name(self.name))
    }
}

/// Brings the database up to date: all pending migrations and their records in
/// one transaction, or none of them.
pub fn apply_migrations(connection: &mut Connection) -> Result<(), MigrateError> {
    apply_migrations_from(connection, MIGRATIONS)
}

/// As [`apply_migrations`], with a given list. A shorter one leaves the
/// database an older build would have, which is what tests need it for.
pub fn apply_migrations_from(
    connection: &mut Connection,
    migrations: &[Migration],
) -> Result<(), MigrateError> {
    // Immediate, so that what is pending cannot change between asking and
    // applying, even with a second process on the same file.
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    prepare_records(&transaction, migrations)?;

    let applied: Vec<Option<String>> = transaction
        .prepare("SELECT name FROM __drizzle_migrations")?
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;

    for migration in migrations {
        if applied
            .iter()
            .any(|name| name.as_deref() == Some(migration.name))
        {
            continue;
        }

        for statement in migration.sql.split(STATEMENT_BREAK) {
            transaction.execute(statement, [])?;
        }

        transaction.execute(
            "INSERT INTO __drizzle_migrations (hash, created_at, name, applied_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                migration.hash(),
                migration.created_at()?,
                migration.name,
                iso_timestamp(Timestamp::now()),
            ],
        )?;
    }

    Ok(transaction.commit()?)
}

/// `Date.prototype.toISOString`: always milliseconds, always `Z`.
fn iso_timestamp(time: Timestamp) -> String {
    time.strftime("%Y-%m-%dT%H:%M:%S.%3fZ").to_string()
}

fn prepare_records(
    transaction: &Transaction<'_>,
    migrations: &[Migration],
) -> Result<(), MigrateError> {
    let exists = transaction
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = '__drizzle_migrations'",
            [],
            |_| Ok(()),
        )
        .optional()?
        .is_some();

    if !exists {
        transaction.execute(CREATE_TABLE, [])?;
        return Ok(());
    }

    let has_names: bool = transaction.query_row(
        "SELECT count(*) FROM pragma_table_info('__drizzle_migrations') WHERE name = 'name'",
        [],
        |row| row.get(0),
    )?;

    if has_names {
        Ok(())
    } else {
        name_records(transaction, migrations)
    }
}

/// Upgrades the records an earlier Drizzle wrote without names. Each is matched
/// by its time, or by its hash when no migration or more than one has that
/// time. One that matches nothing stops the upgrade, because running on would
/// apply migrations twice.
fn name_records(
    transaction: &Transaction<'_>,
    migrations: &[Migration],
) -> Result<(), MigrateError> {
    let records: Vec<(i64, String, Option<i64>)> = transaction
        .prepare(
            "SELECT id, hash, CAST(created_at AS INTEGER) FROM __drizzle_migrations ORDER BY id",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<Result<_, _>>()?;

    let mut known = Vec::with_capacity(migrations.len());
    for migration in migrations {
        known.push((migration.name, migration.created_at()?, migration.hash()));
    }

    let mut named = Vec::with_capacity(records.len());
    let mut unmatched = 0;

    for (id, hash, created_at) in records {
        // Folder times have whole seconds; old journals recorded milliseconds.
        let second = created_at.map(|time| time - time.rem_euclid(1000));
        let same_time: Vec<_> = known
            .iter()
            .filter(|(_, time, _)| Some(*time) == second)
            .collect();

        let name = match same_time.as_slice() {
            [(name, _, _)] => Some(*name),
            [] => known
                .iter()
                .find(|known| known.2 == hash)
                .map(|known| known.0),
            several => several
                .iter()
                .find(|known| known.2 == hash)
                .map(|known| known.0),
        };

        match name {
            Some(name) => named.push((id, name)),
            None => unmatched += 1,
        }
    }

    if unmatched > 0 {
        return Err(MigrateError::Unmatched(unmatched));
    }

    transaction.execute(
        "ALTER TABLE __drizzle_migrations ADD COLUMN \"name\" text",
        [],
    )?;
    transaction.execute(
        "ALTER TABLE __drizzle_migrations ADD COLUMN \"applied_at\" TEXT",
        [],
    )?;

    for (id, name) in named {
        transaction.execute(
            "UPDATE __drizzle_migrations SET name = ?2 WHERE id = ?1",
            params![id, name],
        )?;
    }

    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn lists_every_migration_in_the_folder() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/migrations");
        let mut names: Vec<String> = std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter_map(|name| Some(name.strip_suffix(".sql")?.to_owned()))
            .collect();
        names.sort();

        let listed: Vec<_> = MIGRATIONS.iter().map(|migration| migration.name).collect();
        assert_eq!(listed, names);
    }

    #[test]
    fn writes_times_as_javascript_does() {
        let time = Timestamp::from_millisecond(1_797_539_200_007).unwrap();
        assert_eq!(iso_timestamp(time), "2026-12-17T20:26:40.007Z");
    }
}
