use std::sync::{Arc, Mutex};

use kisa_contracts::{AccountId, EventSink, KisaEvent};
use kisa_db::{DatabaseKey, Db, DbOptions, Lane};
use tempfile::TempDir;

pub struct Fixture {
    pub db: Db,
    pub events: Arc<Mutex<Vec<KisaEvent>>>,
    pub directory: TempDir,
}

pub fn account(id: &str) -> AccountId {
    AccountId::new(id).expect("an account id")
}

impl Fixture {
    /// Two connected accounts, whose sign-ins are no real ones.
    pub async fn new() -> Self {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let key = DatabaseKey::from_bytes(&[7; 32]).expect("32 bytes");
        let db = Db::open(DbOptions::new(directory.path().join("mail.sqlite")), key)
            .expect("the database opens");
        let fixture = Self {
            db,
            events: Arc::default(),
            directory,
        };
        fixture
            .execute(
                "INSERT INTO mail_accounts (account_id, created_at, credentials, dialect, email,
                   imap_host, imap_port, imap_security, provider, smtp_host, smtp_port,
                   smtp_security, sort_order, updated_at, username)
                 SELECT value, 0, X'00', 'gmail', value, 'imap.example.com', 993, 'tls', 'gmail',
                   'smtp.example.com', 465, 'tls', 0, 0, value
                 FROM json_each('[\"work@example.com\", \"personal@example.com\"]')",
            )
            .await;

        fixture
    }

    pub fn sink(&self) -> Arc<dyn EventSink> {
        let events = Arc::clone(&self.events);
        Arc::new(move |event: KisaEvent| events.lock().expect("no panic").push(event))
    }

    pub async fn execute(&self, sql: &'static str) {
        self.db
            .write(
                Lane::Foreground,
                "Could not prepare",
                move |transaction, _| transaction.execute_batch(sql),
            )
            .await
            .expect("the write succeeds");
    }

    /// The ids of the pictures stored for an account.
    pub async fn pictures(&self, account_id: &'static str) -> Vec<String> {
        self.db
            .read("Could not read back", move |connection| {
                connection
                    .prepare("SELECT id FROM signature_images WHERE account_email = ?1")?
                    .query_map([account_id], |row| row.get(0))?
                    .collect()
            })
            .await
            .expect("the read succeeds")
    }
}
