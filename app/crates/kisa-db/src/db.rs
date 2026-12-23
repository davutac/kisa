use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use jiff::Timestamp;
use rusqlite::{Connection, Transaction};
use tokio::sync::{oneshot, watch};

use crate::error::{DatabaseError, DatabaseErrorReason, StoreError, StoreErrorReason};
use crate::job::{run_durable_write, run_read, run_write};
use crate::key::DatabaseKey;
use crate::migrate::apply_migrations;
use crate::open::{PageCache, open_encrypted, open_reader};
pub use crate::queue::Lane;
use crate::queue::{Job, Queue};

/// The wall clock in Unix milliseconds. Tests give their own.
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

pub fn system_clock() -> Clock {
    Arc::new(|| Timestamp::now().as_millisecond())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The app's mode: a writer thread and a reader thread.
    Threads,
    /// Jobs run on the task that awaits them. For tests that pause tokio's
    /// time: a paused clock jumps ahead whenever the runtime is idle, and it
    /// cannot see a job running on another thread, so timers would fire early.
    Inline,
}

pub struct DbOptions {
    pub path: PathBuf,
    pub clock: Clock,
    pub mode: Mode,
}

impl DbOptions {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            clock: system_clock(),
            mode: Mode::Threads,
        }
    }
}

/// The open database: one connection that writes and one that only reads, so a
/// list page never waits behind a batch of bodies.
///
/// Clones share both. [`Db::close`] ends it for all of them; when the last
/// clone goes without that, the threads finish what they accepted and close the
/// file on their own.
#[derive(Clone)]
pub struct Db(Arc<Inner>);

struct Inner {
    clock: Clock,
    backend: Backend,
}

enum Backend {
    Threads(Threads),
    /// `None` once closed.
    Inline(Mutex<Option<Box<Connections>>>),
}

struct Connections {
    writer: Connection,
    reader: Connection,
}

struct Threads {
    writes: Arc<Queue>,
    reads: Arc<Queue>,
    /// How closing went, once it has.
    closed: watch::Receiver<Option<Result<(), StoreError>>>,
}

impl fmt::Debug for Db {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Db")
    }
}

const CLOSE: &str = "Could not close the database";

impl Db {
    /// Creates the folder, opens and migrates the database, then starts the
    /// reader. Whatever was opened is closed again if a later step fails. The
    /// key is wiped either way.
    ///
    /// Blocks, for as long as a migration of the whole mailbox takes: call it
    /// off the UI thread.
    pub fn open(options: DbOptions, key: DatabaseKey) -> Result<Self, DatabaseError> {
        use DatabaseErrorReason::{CreateDirectory, Migrate, Open};

        if let Some(directory) = options.path.parent() {
            std::fs::create_dir_all(directory)
                .map_err(|error| DatabaseError::new(CreateDirectory, error))?;
        }

        let mut writer = open_encrypted(&options.path, &key, PageCache::Writer)
            .map_err(|error| DatabaseError::new(Open, error))?;
        apply_migrations(&mut writer).map_err(|error| DatabaseError::new(Migrate, error))?;
        let reader =
            open_reader(&options.path, &key).map_err(|error| DatabaseError::new(Open, error))?;
        let connections = Connections { writer, reader };

        let backend = match options.mode {
            Mode::Inline => Backend::Inline(Mutex::new(Some(Box::new(connections)))),
            Mode::Threads => Backend::Threads(
                Threads::start(connections).map_err(|error| DatabaseError::new(Open, error))?,
            ),
        };

        Ok(Self(Arc::new(Inner {
            clock: options.clock,
            backend,
        })))
    }

    /// Runs `job` in one transaction, with the time in Unix milliseconds. When
    /// this returns, the write is committed and every later read sees it.
    ///
    /// Dropping the future gives up the place in the queue. A job that has
    /// already started runs to its end, and commits, unseen.
    ///
    /// `what` is the sentence shown if it fails.
    pub async fn write<T, F>(&self, lane: Lane, what: &'static str, job: F) -> Result<T, StoreError>
    where
        T: Send + 'static,
        F: FnOnce(&Transaction<'_>, i64) -> rusqlite::Result<T> + Send + 'static,
    {
        let clock = Arc::clone(&self.0.clock);
        let run = move |connection: &mut Connection| {
            run_write(connection, what, |transaction| job(transaction, clock()))
        };

        match &self.0.backend {
            Backend::Threads(threads) => submit(&threads.writes, lane, what, run).await,
            Backend::Inline(connections) => {
                run_inline(connections, what, |both| run(&mut both.writer))
            }
        }
    }

    /// [`write`](Self::write), and on the disk when it returns, so that not even
    /// a power cut undoes it. It is slow: for what must be known before something
    /// is done that cannot be taken back.
    pub async fn write_durably<T, F>(
        &self,
        lane: Lane,
        what: &'static str,
        job: F,
    ) -> Result<T, StoreError>
    where
        T: Send + 'static,
        F: FnOnce(&Transaction<'_>, i64) -> rusqlite::Result<T> + Send + 'static,
    {
        let clock = Arc::clone(&self.0.clock);
        let run = move |connection: &mut Connection| {
            run_durable_write(connection, what, |transaction| job(transaction, clock()))
        };

        match &self.0.backend {
            Backend::Threads(threads) => submit(&threads.writes, lane, what, run).await,
            Backend::Inline(connections) => {
                run_inline(connections, what, |both| run(&mut both.writer))
            }
        }
    }

    /// Runs `job` on the reading connection, which cannot write. All its
    /// statements see the same moment of the database, and every write that was
    /// acknowledged before it began. It must not begin a transaction of its own.
    pub async fn read<T, F>(&self, what: &'static str, job: F) -> Result<T, StoreError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
    {
        let run = move |connection: &mut Connection| run_read(connection, what, job);

        match &self.0.backend {
            Backend::Threads(threads) => submit(&threads.reads, Lane::Foreground, what, run).await,
            Backend::Inline(connections) => {
                run_inline(connections, what, |both| run(&mut both.reader))
            }
        }
    }

    /// Refuses new jobs, lets the accepted ones finish, and closes the file,
    /// folding the write-ahead log into it. Safe to call again, and to drop:
    /// closing goes on.
    pub async fn close(&self) -> Result<(), StoreError> {
        match &self.0.backend {
            Backend::Threads(threads) => {
                threads.stop();
                let mut closed = threads.closed.clone();
                let gone = StoreError::new(CLOSE, StoreErrorReason::Panicked);

                closed
                    .wait_for(Option::is_some)
                    .await
                    .map_err(|_| gone)?
                    .unwrap_or(Err(gone))
            }
            Backend::Inline(connections) => {
                let both = connections
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take();

                both.map_or(Ok(()), |both| close(both.reader).and(close(both.writer)))
            }
        }
    }
}

fn close(connection: Connection) -> Result<(), StoreError> {
    connection
        .close()
        .map_err(|(_, error)| StoreError::from_sqlite(CLOSE, &error))
}

fn run_inline<T>(
    connections: &Mutex<Option<Box<Connections>>>,
    what: &'static str,
    run: impl FnOnce(&mut Connections) -> Result<T, StoreError>,
) -> Result<T, StoreError> {
    // Jobs catch their own panics, so the lock is never poisoned by one.
    let mut connections = connections.lock().unwrap_or_else(PoisonError::into_inner);

    match connections.as_mut() {
        Some(both) => run(both),
        None => Err(StoreError::new(what, StoreErrorReason::Closed)),
    }
}

async fn submit<T, F>(
    queue: &Queue,
    lane: Lane,
    what: &'static str,
    run: F,
) -> Result<T, StoreError>
where
    T: Send + 'static,
    F: FnOnce(&mut Connection) -> Result<T, StoreError> + Send + 'static,
{
    let (reply, answer) = oneshot::channel();
    let job: Job = Box::new(move |connection| {
        // Nobody is waiting any more, so the work is not wanted.
        if reply.is_closed() {
            return;
        }

        let _ = reply.send(run(connection));
    });

    if !queue.push(lane, job) {
        return Err(StoreError::new(what, StoreErrorReason::Closed));
    }

    answer
        .await
        .unwrap_or_else(|_| Err(StoreError::new(what, StoreErrorReason::Closed)))
}

fn work(queue: &Queue, connection: &mut Connection) {
    while let Some(job) = queue.next() {
        job(connection);
    }
}

impl Threads {
    fn start(connections: Connections) -> std::io::Result<Self> {
        let Connections {
            mut writer,
            mut reader,
        } = connections;
        let writes = Arc::new(Queue::default());
        let reads = Arc::new(Queue::default());
        let (report, closed) = watch::channel(None);

        let threads = Self {
            writes: Arc::clone(&writes),
            reads: Arc::clone(&reads),
            closed,
        };

        let reading = thread::Builder::new()
            .name("kisa-db-read".into())
            .spawn(move || {
                work(&reads, &mut reader);
                close(reader)
            })?;

        // The writer waits for the reader and closes last: SQLite folds the log
        // into the file only when its last connection closes. If this thread
        // cannot start, `threads` is dropped and that stops the reader.
        thread::Builder::new()
            .name("kisa-db-write".into())
            .spawn(move || {
                work(&writes, &mut writer);
                let reader = reading
                    .join()
                    .unwrap_or(Err(StoreError::new(CLOSE, StoreErrorReason::Panicked)));
                let result = close(writer).and(reader);

                if let Err(error) = &result {
                    tracing::warn!(reason = %error.reason, "the database did not close cleanly");
                }

                report.send_replace(Some(result));
            })?;

        Ok(threads)
    }

    fn stop(&self) {
        self.writes.close();
        self.reads.close();
    }
}

impl Drop for Threads {
    fn drop(&mut self) {
        self.stop();
    }
}
