//! Choosing the files, running the import, and what the app asks about one that waits.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kisa_contracts::{
    ConfirmDialog, DEMO_MODE_REFUSAL, EventSink, FileFilter, ImportFileKind, ImportProgress,
    ImportSessionId, ImportState, ImportStatus, KisaEvent, OpenFileDialog, Reply, RestartKind,
    Sealer, ShellPort, UserError, UserFile, fallback,
};
use kisa_db::DatabaseKey;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::activation::{Activation, ActivationError, activate};
use crate::dialogs::ask;
use crate::files::Files;
use crate::manifest::Manifest;
use crate::prepare::{PrepareError, prepare_database};
use crate::recovery_key;
use crate::staging::{copy_database, discard_waiting, finish_copy, remove_database};

const FAILED: &str = fallback::IMPORT_DATABASE;

const VALIDATION_FAILED: &str = "This database could not be opened with its recovery key. Databases from Kisa versions before the IMAP mail engine can't be imported.";

pub struct DatabaseImportOptions {
    /// The current database, which an import replaces.
    pub database: PathBuf,
    /// A development build keeps its files apart and can only quit, not relaunch.
    pub is_development: bool,
    /// The demo profile lasts for one launch, so there is nothing to import into.
    pub is_demo: bool,
}

/// The files chosen so far.
#[derive(Clone, PartialEq)]
struct Selection {
    session: ImportSessionId,
    database: Option<PathBuf>,
    recovery_key: Option<PathBuf>,
}

#[derive(Clone, Default)]
struct Run {
    /// Quit stops the import with this.
    stop: CancellationToken,
    /// Cancelled once the import has ended and cleaned up after itself.
    ended: CancellationToken,
}

/// What this process is doing about an import. Whether one waits for a restart is not kept here:
/// the manifest is that fact, so it is read from disk whenever it is asked for and cannot go
/// stale.
#[derive(Default)]
enum State {
    #[default]
    Idle,
    Selecting(Selection),
    Importing(Run),
}

pub(crate) type Prepare = dyn Fn(&Path, &DatabaseKey, &dyn Sealer, &CancellationToken) -> Result<(), PrepareError>
    + Send
    + Sync;

/// Imports a database with its recovery key. Clones share one import: there is never more than
/// one at a time.
#[derive(Clone)]
pub struct DatabaseImport(Arc<Inner>);

pub(crate) struct Inner {
    pub(crate) options: DatabaseImportOptions,
    pub(crate) sealer: Arc<dyn Sealer>,
    pub(crate) shell: Arc<dyn ShellPort>,
    pub(crate) events: Arc<dyn EventSink>,
    pub(crate) files: Files,
    pub(crate) prepare: Box<Prepare>,
    state: Mutex<State>,
    /// Held while the manifest is replaced or discarded, so that neither removes what the other
    /// has just written.
    manifest: Mutex<()>,
}

/// The names of one import's copy.
#[derive(Clone)]
struct Staged {
    manifest: Manifest,
    database: PathBuf,
    key: PathBuf,
}

/// Why an import did not become ready. The words for the user are fixed; the cause is for the log
/// and holds no path.
enum Failure {
    Stopped,
    Refused(String),
    Other(String),
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self::Other(error.to_string())
    }
}

impl From<PrepareError> for Failure {
    fn from(error: PrepareError) -> Self {
        match error {
            PrepareError::Refused(cause) => Self::Refused(cause),
            PrepareError::Unavailable => Self::Other(error.to_string()),
        }
    }
}

impl From<Failure> for UserError {
    fn from(failure: Failure) -> Self {
        match failure {
            // A stop is not a verdict on the database.
            Failure::Stopped => FAILED.into(),
            Failure::Refused(cause) => {
                tracing::warn!(cause, "refused a database import");
                VALIDATION_FAILED.into()
            }
            Failure::Other(cause) => {
                tracing::warn!(cause, "a database import failed");
                FAILED.into()
            }
        }
    }
}

impl DatabaseImport {
    pub fn new(
        options: DatabaseImportOptions,
        sealer: Arc<dyn Sealer>,
        shell: Arc<dyn ShellPort>,
        events: Arc<dyn EventSink>,
    ) -> Self {
        Self::with(
            options,
            sealer,
            shell,
            events,
            Files::default(),
            Box::new(prepare_database),
        )
    }

    pub(crate) fn with(
        options: DatabaseImportOptions,
        sealer: Arc<dyn Sealer>,
        shell: Arc<dyn ShellPort>,
        events: Arc<dyn EventSink>,
        files: Files,
        prepare: Box<Prepare>,
    ) -> Self {
        Self(Arc::new(Inner {
            options,
            sealer,
            shell,
            events,
            files,
            prepare,
            state: Mutex::default(),
            manifest: Mutex::default(),
        }))
    }

    /// Swaps in the import that waits for this start, or finishes or undoes one that an earlier
    /// start began. Call it at every start, before anything reads the database's key or opens the
    /// database. After an error neither may be touched: they may not be a pair.
    ///
    /// Blocks, for as long as copying the whole database takes: call it off the UI thread.
    pub fn activate_waiting(&self) -> Result<Activation, ActivationError> {
        let may_sweep = !matches!(*self.state(), State::Importing(_));

        activate(&self.0.files, &self.0.options.database, may_sweep)
    }

    /// Starts choosing files. An earlier choice that led nowhere is forgotten.
    pub fn begin(&self) -> Reply<ImportSessionId> {
        // Every later step needs this session, so refusing it refuses them all.
        if self.0.options.is_demo {
            return Err(DEMO_MODE_REFUSAL.into());
        }

        let mut state = self.state();

        if matches!(*state, State::Importing(_)) {
            return Err(FAILED.into());
        }

        let session = ImportSessionId::new(Uuid::new_v4().to_string()).map_err(|_| FAILED)?;
        *state = State::Selecting(Selection {
            session: session.clone(),
            database: None,
            recovery_key: None,
        });

        Ok(session)
    }

    /// Forgets the chosen files. An import that already runs goes on.
    pub fn cancel(&self, session: &ImportSessionId) {
        let mut state = self.state();

        if matches!(&*state, State::Selecting(selection) if selection.session == *session) {
            *state = State::Idle;
        }
    }

    /// Asks for one of the two files. Answers its name to show, or `None` when the user cancelled,
    /// which leaves the session as it was.
    pub async fn select_file(
        &self,
        session: &ImportSessionId,
        kind: ImportFileKind,
    ) -> Reply<Option<String>> {
        self.selection(session)?;

        let dialog = match kind {
            ImportFileKind::Database => OpenFileDialog {
                title: "Choose Kisa database".into(),
                filters: vec![FileFilter {
                    name: "SQLite database".into(),
                    extensions: ["sqlite", "sqlite3", "db"].map(String::from).to_vec(),
                }],
                parent: None,
            },
            ImportFileKind::RecoveryKey => OpenFileDialog {
                title: "Choose database recovery key".into(),
                filters: vec![recovery_key::file_filter()],
                parent: None,
            },
        };
        let file = ask(|done| self.0.shell.choose_file(dialog, done))
            .await
            .map_err(|_| FAILED)?;

        match file {
            Some(file) => self.attach_file(session, kind, file).await,
            None => Ok(None),
        }
    }

    /// Takes a file the user chose or dropped, if it is of the right kind. Answers its name to
    /// show.
    pub async fn attach_file(
        &self,
        session: &ImportSessionId,
        kind: ImportFileKind,
        file: UserFile,
    ) -> Reply<Option<String>> {
        let path = file.path().to_owned();
        self.selection(session)?;

        if !is_expected(&path, kind) {
            return Err(FAILED.into());
        }

        let checked = path.clone();
        let is_file = blocking(move || fs::metadata(checked)).await?.is_file();
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());

        // The user may have cancelled meanwhile.
        match &mut *self.state() {
            State::Selecting(selection) if selection.session == *session && is_file => {
                match kind {
                    ImportFileKind::Database => selection.database = Some(path),
                    ImportFileKind::RecoveryKey => selection.recovery_key = Some(path),
                }

                Ok(name)
            }
            _ => Err(FAILED.into()),
        }
    }

    /// Runs the import. Succeeds once it waits for a restart and the user has answered whether to
    /// do that now. It goes on when the caller stops waiting; only [`Self::stop`] ends it.
    pub async fn import(&self, session: &ImportSessionId) -> Reply<()> {
        let selection = self.selection(session)?;
        let (Some(source), Some(recovery_key)) =
            (selection.database.clone(), selection.recovery_key.clone())
        else {
            return Err(FAILED.into());
        };
        let current = self.0.options.database.clone();
        let chosen = source.clone();

        if blocking(move || is_same_file(&chosen, &current)).await? {
            return Err(FAILED.into());
        }

        let running = self.start(&selection)?;
        let import = self.clone();

        tokio::spawn(async move {
            import
                .stage(source, recovery_key, &running.run.stop)
                .await?;
            import.offer_restart(&running.run.stop).await;

            Ok(())
        })
        .await
        .unwrap_or_else(|_| Err(FAILED.into()))
    }

    /// Whether an import runs or waits, read from disk.
    pub async fn status(&self) -> Reply<ImportStatus> {
        let restart = if self.0.options.is_development {
            RestartKind::Quit
        } else {
            RestartKind::Relaunch
        };
        let state = if self.is_importing() {
            ImportState::Importing
        } else if self
            .has_waiting()
            .await
            .map_err(|_| fallback::DATABASE_IMPORT_STATUS)?
        {
            ImportState::RestartPending
        } else {
            ImportState::None
        };

        Ok(ImportStatus { restart, state })
    }

    /// Drops an import that waits for a restart, so that the next start keeps the current
    /// database. Refused while an import runs, which writes the same manifest.
    pub async fn discard(&self) -> Reply<()> {
        let failed = fallback::DISCARD_DATABASE_IMPORT;

        if self.is_importing() {
            return Err(failed.into());
        }

        let import = self.clone();
        blocking(move || {
            let _guard = lock(&import.0.manifest);
            discard_waiting(&import.0.files, &import.0.options.database)
        })
        .await
        .map_err(|_| failed.into())
    }

    /// Restarts to activate a waiting import. Fails when there is none.
    pub async fn restart(&self) -> Reply<()> {
        let failed = fallback::RESTART_FOR_DATABASE_IMPORT;

        if !self.has_waiting().await.map_err(|_| failed)? || self.is_importing() {
            return Err(failed.into());
        }

        self.restart_or_quit();

        Ok(())
    }

    /// Stops a running import and waits until it has cleaned up. For quitting. An import that is
    /// already ready stays so, and a later answer to its prompt does nothing.
    pub async fn stop(&self) {
        let run = match &*self.state() {
            State::Importing(run) => run.clone(),
            _ => return,
        };

        run.stop.cancel();
        run.ended.cancelled().await;
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.0.state)
    }

    fn is_importing(&self) -> bool {
        matches!(*self.state(), State::Importing(_))
    }

    fn selection(&self, session: &ImportSessionId) -> Result<Selection, UserError> {
        match &*self.state() {
            State::Selecting(selection) if selection.session == *session => Ok(selection.clone()),
            _ => Err(FAILED.into()),
        }
    }

    /// Fails when the choice is no longer the one that was checked.
    fn start(&self, checked: &Selection) -> Result<Running, UserError> {
        let mut state = self.state();

        if !matches!(&*state, State::Selecting(selection) if selection == checked) {
            return Err(FAILED.into());
        }

        let run = Run::default();
        *state = State::Importing(run.clone());

        Ok(Running {
            import: self.clone(),
            run,
        })
    }

    async fn has_waiting(&self) -> io::Result<bool> {
        let manifest = Manifest::path(&self.0.options.database);

        blocking(move || manifest.try_exists())
            .await
            .map_err(|_| io::ErrorKind::Other.into())
    }

    fn progress(&self, progress: ImportProgress) {
        self.0
            .events
            .send(KisaEvent::DatabaseImportProgress(progress));
    }

    /// Everything up to a manifest that the next start acts on. What it made is removed again if
    /// it does not get there.
    async fn stage(
        &self,
        source: PathBuf,
        recovery_key: PathBuf,
        stop: &CancellationToken,
    ) -> Reply<()> {
        let database = &self.0.options.database;
        let manifest = Manifest::new(database);
        let staged = Staged {
            database: manifest.staged_database(database),
            key: manifest.staged_key(database),
            manifest,
        };

        let ready = self.make_ready(&staged, source, recovery_key, stop).await;

        if ready.is_err() {
            let import = self.clone();
            // What cannot be removed now is swept away at the next start.
            let _ = blocking(move || {
                remove_database(&import.0.files, &staged.database)?;
                import.0.files.remove(&staged.key)
            })
            .await;
        }

        ready.map_err(Into::into)
    }

    async fn make_ready(
        &self,
        staged: &Staged,
        source: PathBuf,
        recovery_key: PathBuf,
        stop: &CancellationToken,
    ) -> Result<(), Failure> {
        let key = until_stopped(stop, move || recovery_key::read(&recovery_key)).await?;

        self.progress(ImportProgress::Copying);
        let (import, copy, token) = (self.clone(), staged.database.clone(), stop.clone());
        until_stopped(stop, move || {
            copy_database(&import.0.files, &source, &copy, &token)
        })
        .await?;

        self.progress(ImportProgress::Validating);
        let (import, copy, token) = (self.clone(), staged.database.clone(), stop.clone());
        let key = until_stopped(stop, move || {
            (import.0.prepare)(&copy, &key, &*import.0.sealer, &token).map(|()| key)
        })
        .await?;

        self.progress(ImportProgress::Preparing);
        let (import, files) = (self.clone(), staged.clone());
        until_stopped(stop, move || {
            finish_copy(
                &import.0.files,
                &files.database,
                &files.key,
                &key,
                &*import.0.sealer,
            )
        })
        .await?;

        // From here the import is carried through: replacing the manifest is short, and half of it
        // would lose the import already waiting.
        let (import, manifest) = (self.clone(), staged.manifest.clone());
        blocking(move || {
            let _guard = lock(&import.0.manifest);
            let database = &import.0.options.database;
            discard_waiting(&import.0.files, database)?;
            manifest.write(&import.0.files, database)
        })
        .await?;
        self.progress(ImportProgress::Ready);

        Ok(())
    }

    async fn offer_restart(&self, stop: &CancellationToken) {
        let is_development = self.0.options.is_development;
        let question = ConfirmDialog {
            title: "Restart Kisa to finish".into(),
            message: "The database import is ready.".into(),
            detail: if is_development {
                "Run the development command again after Kisa quits. The imported database will be activated during startup."
            } else {
                "Kisa will activate the validated database during startup."
            }
            .into(),
            accept: if is_development { "Quit Now" } else { "Restart Now" }.into(),
            refuse: "Later".into(),
            accept_is_default: true,
            warning: false,
        };

        // Quitting can begin with the question open. The import is ready and waits for the next
        // start; an answer after that must not relaunch an app that is being quit.
        let answer = tokio::select! {
            biased;
            () = stop.cancelled() => return,
            answer = ask(|done| self.0.shell.confirm(question, done)) => answer,
        };

        if matches!(answer, Ok(true)) {
            self.restart_or_quit();
        }
    }

    /// A development build cannot relaunch: the command that started it owns it.
    fn restart_or_quit(&self) {
        if self.0.options.is_development {
            self.0.shell.quit();
        } else {
            self.0.shell.relaunch();
        }
    }
}

/// Makes the import be over however it ends, a panic included.
struct Running {
    import: DatabaseImport,
    run: Run,
}

impl Drop for Running {
    fn drop(&mut self) {
        *self.import.state() = State::Idle;
        self.run.ended.cancel();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Nothing panics while these are held.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

async fn blocking<T, E>(work: impl FnOnce() -> Result<T, E> + Send + 'static) -> Result<T, Failure>
where
    T: Send + 'static,
    E: Into<Failure> + Send + 'static,
{
    match tokio::task::spawn_blocking(work).await {
        Ok(result) => result.map_err(Into::into),
        Err(_) => Err(Failure::Other("the work panicked".into())),
    }
}

/// Waits for one step of the import, or stops waiting when the app quits. A copy cannot itself be
/// interrupted; what it leaves is removed when the import ends, or by the sweep at the next start.
async fn until_stopped<T, E>(
    stop: &CancellationToken,
    work: impl FnOnce() -> Result<T, E> + Send + 'static,
) -> Result<T, Failure>
where
    T: Send + 'static,
    E: Into<Failure> + Send + 'static,
{
    tokio::select! {
        biased;
        () = stop.cancelled() => Err(Failure::Stopped),
        result = blocking(work) => result,
    }
}

fn is_expected(path: &Path, kind: ImportFileKind) -> bool {
    let extension = path
        .extension()
        .map(|extension| extension.to_string_lossy().to_lowercase());
    let extension = extension.as_deref();

    match kind {
        ImportFileKind::Database => matches!(extension, Some("db" | "sqlite" | "sqlite3")),
        ImportFileKind::RecoveryKey => extension == Some(recovery_key::EXTENSION),
    }
}

/// However the two are written: the current database is open and cannot replace itself.
fn is_same_file(chosen: &Path, current: &Path) -> io::Result<bool> {
    match current.canonicalize() {
        Ok(current) => Ok(chosen.canonicalize()? == current),
        // Nothing there to be the same as.
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}
