//! A temporary encrypted database for one test, and the store over it.

use std::sync::Arc;

use futures::FutureExt;
use kisa_db::rusqlite::types::Value;
use kisa_db::rusqlite::{self, Connection, Transaction, params};
use kisa_db::{DatabaseKey, Db, DbOptions, Lane, Mode};
use kisa_mail::ids::AccountId;
use kisa_mail::store::DialectKind;
use kisa_store::correspondents::CorrespondentCache;
use kisa_store::store::SqliteMailStore;
use tempfile::TempDir;

/// When everything a test writes is written.
pub const NOW: i64 = 1_800_000_000_000;

/// Its file goes when this is dropped.
pub struct TestDb {
    pub db: Db,
    _directory: TempDir,
}

impl TestDb {
    /// Jobs run at once, on the task that awaits them, so tests may pause the clock.
    pub fn open() -> Self {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let options = DbOptions {
            clock: Arc::new(|| NOW),
            mode: Mode::Inline,
            path: directory.path().join("mail.sqlite"),
        };
        let key = DatabaseKey::from_bytes(&[7; 32]).expect("32 bytes");

        Self {
            db: Db::open(options, key).expect("the database opens"),
            _directory: directory,
        }
    }

    pub fn store(&self) -> SqliteMailStore {
        SqliteMailStore::new(self.db.clone(), Arc::new(CorrespondentCache::default()))
    }

    /// A connected account. Its sign-in is no real one.
    pub fn insert_account(&self, account_id: &AccountId, dialect: DialectKind) {
        let account_id = account_id.clone();
        self.write(move |transaction| {
            transaction.execute(
                "INSERT INTO mail_accounts (account_id, created_at, credentials, dialect, email,
                   imap_host, imap_port, imap_security, provider, smtp_host, smtp_port,
                   smtp_security, sort_order, updated_at, username)
                 VALUES (?1, 0, X'00', ?2, ?1, 'imap.example.com', 993, 'tls', ?3,
                   'smtp.example.com', 465, 'tls', 0, 0, ?1)",
                params![
                    account_id.as_str(),
                    dialect.as_str(),
                    match dialect {
                        DialectKind::Generic => "icloud",
                        DialectKind::Gmail => "gmail",
                    }
                ],
            )
        });
    }

    /// Runs statements that take no parameters, as a build before this one, another app or time
    /// would have left the rows.
    pub fn execute(&self, sql: &'static str) {
        self.write(move |transaction| transaction.execute_batch(sql));
    }

    /// The one row a query gives, with the storage class of every value.
    pub fn row(&self, sql: &'static str) -> Vec<Value> {
        let mut rows = self.rows(sql);
        assert_eq!(rows.len(), 1, "one row");

        rows.remove(0)
    }

    pub fn rows(&self, sql: &'static str) -> Vec<Vec<Value>> {
        self.read(move |connection| {
            let mut statement = connection.prepare(sql)?;
            let columns = statement.column_count();

            statement
                .query_map([], |row| {
                    (0..columns).map(|column| row.get(column)).collect()
                })?
                .collect()
        })
    }

    pub fn read<T: Send + 'static>(
        &self,
        run: impl FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
    ) -> T {
        self.db
            .read("Could not read back", run)
            .now_or_never()
            .expect("jobs run at once")
            .expect("the read succeeds")
    }

    pub fn write<T: Send + 'static>(
        &self,
        run: impl FnOnce(&Transaction<'_>) -> rusqlite::Result<T> + Send + 'static,
    ) -> T {
        self.db
            .write(Lane::Foreground, "Could not prepare", |transaction, _| {
                run(transaction)
            })
            .now_or_never()
            .expect("jobs run at once")
            .expect("the write succeeds")
    }
}

pub fn text(text: &str) -> Value {
    Value::Text(text.to_owned())
}
