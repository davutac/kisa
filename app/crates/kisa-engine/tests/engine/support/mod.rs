//! An engine on the real encrypted store, with mail servers in memory and the rest of the app
//! stood in for.
//!
//! Tests run on one thread with Tokio's clock paused, so waits end as soon as nothing else can
//! happen, and never by the length of a sleep.

pub mod mail;
pub mod ports;

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use futures::FutureExt;
use kisa_contracts::{
    AccountId, EventSink, IndexStatus, InlineImageRetention, KisaEvent, Mailbox, MailboxPlace,
    ShellPort, ThreadId, ThreadKey, ThreadPageRequest, ThreadSummary,
};
use kisa_db::rusqlite::types::FromSql;
use kisa_db::rusqlite::{self, params};
use kisa_db::{Clock, DatabaseKey, Db, DbOptions, Lane, Mode};
use kisa_demo::{MemoryServer, MemoryServers};
use kisa_engine::ports::{Categorizer, Notifier, SenderBrands, SignIns};
use kisa_engine::{Engine, EngineOptions, SyncSource};
use kisa_mail::session::ImapConnector;
use kisa_mail::store::DialectKind;
use tempfile::TempDir;
use tokio::time::Instant;

use ports::{FakeBrands, FakeCategorizer, FakeNotifier, FakeShell, FakeSignIns, Recorder};

/// When every test begins.
pub const NOW: i64 = 1_800_000_000_000;

pub fn account(id: &str) -> AccountId {
    AccountId::new(id).expect("a valid id")
}

/// What the engine asks things of, which outlives an engine that is restarted.
#[derive(Default)]
pub struct App {
    pub brands: Arc<FakeBrands>,
    pub categorizer: Arc<FakeCategorizer>,
    pub events: Arc<Recorder>,
    pub notifier: Arc<FakeNotifier>,
    pub shell: Arc<FakeShell>,
}

impl App {
    fn engine(&self, servers: &MemoryServers, db: &Db, clock: &Clock) -> Engine {
        Engine::new(EngineOptions {
            brands: Arc::clone(&self.brands) as Arc<dyn SenderBrands>,
            categorizer: Arc::clone(&self.categorizer) as Arc<dyn Categorizer>,
            clock: Arc::clone(clock),
            connector: Arc::new(servers.clone()) as Arc<dyn ImapConnector>,
            db: db.clone(),
            events: Arc::clone(&self.events) as Arc<dyn EventSink>,
            inline_image_retention: Arc::new(InlineImageRetention::default),
            notifier: Arc::clone(&self.notifier) as Arc<dyn Notifier>,
            shell: Arc::clone(&self.shell) as Arc<dyn ShellPort>,
            sign_ins: Arc::new(FakeSignIns) as Arc<dyn SignIns>,
        })
    }
}

pub struct World {
    pub app: App,
    clock: Clock,
    pub db: Db,
    pub directory: TempDir,
    pub engine: Engine,
    pub servers: MemoryServers,
    /// Time the computer slept, which Tokio's clock does not count.
    pub slept_ms: Arc<AtomicI64>,
}

impl World {
    /// The accounts are connected, and nothing runs yet.
    pub fn new(servers: impl IntoIterator<Item = (MemoryServer, DialectKind)>) -> Self {
        let (servers, dialects): (Vec<_>, Vec<_>) = servers.into_iter().unzip();
        let directory = tempfile::tempdir().expect("a temporary directory");
        let began = Instant::now();
        let slept_ms = Arc::new(AtomicI64::new(0));
        let slept = Arc::clone(&slept_ms);
        let clock: Clock = Arc::new(move || {
            let elapsed = i64::try_from(began.elapsed().as_millis()).expect("a short test");

            NOW + elapsed + slept.load(Ordering::SeqCst)
        });
        let db = open(&directory, &clock);

        for (server, dialect) in servers.iter().zip(dialects) {
            insert_account(&db, server.account_id(), dialect);
        }

        let servers = MemoryServers::new(servers);
        let app = App::default();

        Self {
            engine: app.engine(&servers, &db, &clock),
            app,
            clock,
            db,
            directory,
            servers,
            slept_ms,
        }
    }

    /// An engine whose loops run and have cached everything.
    pub async fn synced(servers: impl IntoIterator<Item = (MemoryServer, DialectKind)>) -> Self {
        let world = Self::new(servers);
        world.engine.start().await;
        world.catch_up().await;

        world
    }

    /// Quits, and starts again on the same files.
    pub async fn restart(&mut self) {
        self.reopen().await;
        self.engine.start().await;
    }

    /// Quits, and opens the same files again with nothing running yet.
    pub async fn reopen(&mut self) {
        self.engine.stop().await;
        self.db.close().await.expect("the database closes");
        self.db = open(&self.directory, &self.clock);
        self.engine = self.app.engine(&self.servers, &self.db, &self.clock);
    }

    pub fn server(&self, account_id: &AccountId) -> &MemoryServer {
        self.servers.of(account_id).expect("a connected account")
    }

    fn accounts(&self) -> Vec<AccountId> {
        self.column("SELECT account_id FROM mail_accounts ORDER BY account_id")
            .into_iter()
            .map(|id: String| account(&id))
            .collect()
    }

    /// Runs until every account has caught up with its server and has nothing left to do.
    pub async fn catch_up(&self) {
        // The first round may join a cycle that began before. The second follows a whole one, which
        // ends only when nothing is left to index or to label again. When the third has made its
        // pass, all that the one before did has also been told.
        for _ in 0..3 {
            let since = self.app.events.count();
            self.engine.request_sync(None, SyncSource::User);

            for account_id in self.accounts() {
                self.one_pass(since, &account_id).await;
            }
        }
    }

    /// Waits for a pass to end after the first `since` events, and for the index to be complete
    /// after it. A pass that fails with a request waiting is followed by the next at once, and the
    /// two look like one, so it is the end that is waited for and not the beginning.
    async fn one_pass(&self, since: usize, account_id: &AccountId) {
        let is_syncing = |event: &KisaEvent| match event {
            KisaEvent::SyncStatusChanged { account_ids } => Some(account_ids.contains(account_id)),
            _ => None,
        };
        let mut was_syncing = self
            .app
            .events
            .all()
            .iter()
            .take(since)
            .rev()
            .find_map(is_syncing)
            .unwrap_or(false);
        let mut at = since;

        loop {
            let event = self.app.events.at(at).await;
            at += 1;

            if let Some(syncing) = is_syncing(&event) {
                if was_syncing && !syncing {
                    break;
                }

                was_syncing = syncing;
            }
        }

        loop {
            let event = self.app.events.at(at).await;
            at += 1;

            if let KisaEvent::IndexProgressChanged(accounts) = event
                && accounts.iter().any(|progress| {
                    progress.account_id == *account_id && progress.status == IndexStatus::Complete
                })
            {
                return;
            }
        }
    }

    // ------------------------------------------------------------ what the user sees

    pub async fn listed(
        &self,
        accounts: &[&AccountId],
        mailbox: impl Into<MailboxPlace>,
    ) -> Vec<ThreadSummary> {
        self.engine
            .thread_page(ThreadPageRequest {
                account_ids: accounts.iter().map(|id| (*id).clone()).collect(),
                cursor: None,
                mailbox: Some(mailbox.into()),
                unread_only: false,
            })
            .await
            .expect("the list loads")
            .threads
    }

    pub async fn inbox(&self, account_id: &AccountId) -> Vec<ThreadSummary> {
        self.listed(&[account_id], Mailbox::Inbox).await
    }

    /// The conversations of the lists' events since the first `since` events, in order.
    pub fn listed_since(&self, since: usize) -> Vec<ThreadSummary> {
        self.app
            .events
            .all()
            .into_iter()
            .skip(since)
            .filter_map(|event| match event {
                KisaEvent::ThreadListUpdated { changes } => Some(changes),
                _ => None,
            })
            .flatten()
            .filter_map(|change| match change {
                kisa_contracts::ThreadListChange::Upsert(thread) => Some(thread),
                kisa_contracts::ThreadListChange::Remove(_) => None,
            })
            .collect()
    }

    // ------------------------------------------------------------ what is stored

    pub fn column<T: FromSql + Send + 'static>(&self, sql: &'static str) -> Vec<T> {
        self.db
            .read("Could not read back", move |connection| {
                connection
                    .prepare(sql)?
                    .query_map([], |row| row.get(0))?
                    .collect::<rusqlite::Result<_>>()
            })
            .now_or_never()
            .expect("jobs run at once")
            .expect("the read succeeds")
    }

    pub fn execute(&self, sql: &'static str) {
        self.db
            .write(
                Lane::Foreground,
                "Could not prepare",
                move |transaction, _| transaction.execute(sql, []),
            )
            .now_or_never()
            .expect("jobs run at once")
            .expect("the write succeeds");
    }

    pub fn delete_account_row(&self, account_id: &AccountId) {
        let account_id = account_id.clone();
        self.db
            .write(
                Lane::Foreground,
                "Could not prepare",
                move |transaction, _| {
                    transaction.execute(
                        "DELETE FROM mail_accounts WHERE account_id = ?1",
                        [account_id.as_str()],
                    )
                },
            )
            .now_or_never()
            .expect("jobs run at once")
            .expect("the write succeeds");
    }
}

pub fn key(account_id: &AccountId, thread_id: &str) -> ThreadKey {
    ThreadKey {
        account_id: account_id.clone(),
        thread_id: ThreadId::new(thread_id).expect("a valid id"),
    }
}

pub fn key_of(thread: &ThreadSummary) -> ThreadKey {
    ThreadKey {
        account_id: thread.account_id.clone(),
        thread_id: thread.thread_id.clone(),
    }
}

/// Lets everything that can run do so. The paused clock moves only once nothing can, on this thread
/// or on those for blocking work, and then by the least it can.
pub async fn settle() {
    tokio::time::sleep(Duration::from_millis(1)).await;
}

/// Jobs run at once, on the task that awaits them, which leaves the paused clock to the tests.
fn open(directory: &TempDir, clock: &Clock) -> Db {
    let options = DbOptions {
        clock: Arc::clone(clock),
        mode: Mode::Inline,
        path: directory.path().join("mail.sqlite"),
    };
    let key = DatabaseKey::from_bytes(&[7; 32]).expect("32 bytes");

    Db::open(options, key).expect("the database opens")
}

/// A connected account. Its sign-in is no real one.
fn insert_account(db: &Db, account_id: &AccountId, dialect: DialectKind) {
    let account_id = account_id.clone();
    let provider = match dialect {
        DialectKind::Gmail => "gmail",
        DialectKind::Generic => "icloud",
    };
    db.write(
        Lane::Foreground,
        "Could not prepare",
        move |transaction, _| {
            transaction.execute(
                "INSERT INTO mail_accounts (account_id, created_at, credentials, dialect, email,
               imap_host, imap_port, imap_security, provider, smtp_host, smtp_port,
               smtp_security, sort_order, updated_at, username)
             VALUES (?1, 0, X'00', ?2, ?1, 'imap.example.com', 993, 'tls', ?3,
               'smtp.example.com', 465, 'tls', 0, 0, ?1)",
                params![account_id.as_str(), dialect.as_str(), provider],
            )
        },
    )
    .now_or_never()
    .expect("jobs run at once")
    .expect("the account is saved");
}
