use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use kisa_contracts::{
    AccountSetupService, AppTheme, AttachmentPreviewService, ConfirmDialog, Done, EventSink,
    ImportFileKind, ImportProgress, ImportSessionId, KisaEvent, NativeProgress, OpenFileDialog,
    SaveFileDialog, Sealer, ShellPort, ThreadKey, UserFile,
};
use kisa_db::{DatabaseKey, database_key_path, load_or_create_database_key};
use kisa_secrets::{KeyFileSealer, MemoryKeyStore, SecretSealer};
use tempfile::TempDir;
use tokio::sync::Notify;
use zeroize::Zeroizing;

use crate::files::{Files, with_suffix};
use crate::import::{DatabaseImport, DatabaseImportOptions, Prepare};
use crate::recovery_key::encode;

/// Answers dialogs from a list, and keeps those it has no answer for open.
#[derive(Default)]
pub struct FakeShell {
    pub answers: Mutex<VecDeque<bool>>,
    pub chosen_files: Mutex<VecDeque<Option<PathBuf>>>,
    pub save_path: Mutex<Option<PathBuf>>,
    pub questions: Mutex<Vec<ConfirmDialog>>,
    pub file_dialogs: AtomicUsize,
    pub save_dialogs: Mutex<Vec<SaveFileDialog>>,
    pub held: Mutex<Option<Done<bool>>>,
    /// A question is being held.
    pub asked: Notify,
    pub relaunches: AtomicUsize,
    pub quits: AtomicUsize,
}

impl FakeShell {
    pub fn answering(answer: bool) -> Arc<Self> {
        let shell = Self::default();
        shell.answers.lock().unwrap().push_back(answer);
        Arc::new(shell)
    }

    pub fn restarts(&self) -> (usize, usize) {
        let count = |counter: &AtomicUsize| counter.load(Ordering::SeqCst);
        (count(&self.relaunches), count(&self.quits))
    }
}

impl ShellPort for FakeShell {
    fn confirm(&self, dialog: ConfirmDialog, done: Done<bool>) {
        self.questions.lock().unwrap().push(dialog);
        let answer = self.answers.lock().unwrap().pop_front();

        match answer {
            Some(answer) => done(Ok(answer)),
            None => {
                *self.held.lock().unwrap() = Some(done);
                self.asked.notify_one();
            }
        }
    }

    fn choose_file(&self, _: OpenFileDialog, done: Done<Option<UserFile>>) {
        self.file_dialogs.fetch_add(1, Ordering::SeqCst);
        let chosen = self.chosen_files.lock().unwrap().pop_front().unwrap();
        done(Ok(chosen.map(|path| user_file(&path))));
    }

    fn choose_save_path(&self, dialog: SaveFileDialog, done: Done<Option<PathBuf>>) {
        self.save_dialogs.lock().unwrap().push(dialog);
        done(Ok(self.save_path.lock().unwrap().clone()));
    }

    fn relaunch(&self) {
        self.relaunches.fetch_add(1, Ordering::SeqCst);
    }

    fn quit(&self) {
        self.quits.fetch_add(1, Ordering::SeqCst);
    }

    fn open_thread_window(&self, _: ThreadKey, _: Done<()>) {
        unreachable!()
    }
    fn open_attachment_preview(
        &self,
        _: String,
        _: Arc<dyn AttachmentPreviewService>,
        _: Done<()>,
    ) {
        unreachable!()
    }
    fn open_account_setup(&self, _: Arc<dyn AccountSetupService>, _: Done<()>) {
        unreachable!()
    }
    fn focus_account_setup(&self) {
        unreachable!()
    }
    fn close_account_setup(&self) {
        unreachable!()
    }
    fn focus_main_window(&self) {
        unreachable!()
    }
    fn is_main_window_visible(&self) -> bool {
        unreachable!()
    }
    fn set_unread_badge(&self, _: u32) {
        unreachable!()
    }
    fn set_index_progress(&self, _: NativeProgress) {
        unreachable!()
    }
    fn set_tray(&self, _: bool) {
        unreachable!()
    }
    fn set_theme(&self, _: AppTheme) {
        unreachable!()
    }
    fn copy_text(&self, _: Zeroizing<String>, _: Done<()>) {
        unreachable!()
    }
    fn open_external(&self, _: &str) -> bool {
        unreachable!()
    }
    fn show_startup_notice(&self, _: &str, _: &str) {
        unreachable!()
    }
}

pub fn user_file(path: &Path) -> UserFile {
    UserFile::from_a_file_the_user_picked_dropped_or_pasted(path.to_owned(), "").unwrap()
}

/// A sealer whose key is made up and kept in memory.
pub fn sealer() -> Arc<SecretSealer> {
    let store = MemoryKeyStore::default();
    Arc::new(SecretSealer::unlock(&store, Path::new("/none/mail.sqlite")).unwrap())
}

pub fn imported_key() -> DatabaseKey {
    DatabaseKey::from_bytes(&[7; 32]).unwrap()
}

/// A folder with a current database and one to import. Most tests are about the files alone, so
/// theirs hold words in place of databases.
pub struct Profile {
    pub folder: TempDir,
    pub database: PathBuf,
    pub source: PathBuf,
    pub recovery_key: PathBuf,
    pub sealer: Arc<SecretSealer>,
}

pub const CURRENT: [(&str, &str); 3] = [
    ("app.sqlite", "current database"),
    ("app.sqlite.key", "current sealed key"),
    ("app.sqlite-wal", "current wal"),
];

impl Profile {
    pub fn new() -> Self {
        let profile = Self::empty();
        for (name, contents) in CURRENT {
            fs::write(profile.path(name), contents).unwrap();
        }
        fs::write(&profile.source, "imported database").unwrap();
        fs::write(&profile.recovery_key, encode(&imported_key()).unwrap()).unwrap();

        profile
    }

    pub fn empty() -> Self {
        let folder = tempfile::tempdir().unwrap();

        Self {
            database: folder.path().join("app.sqlite"),
            source: folder.path().join("source.sqlite"),
            recovery_key: folder.path().join("source.kisa-key"),
            sealer: sealer(),
            folder,
        }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    pub fn manifest(&self) -> PathBuf {
        with_suffix(&self.database, ".pending-import.json")
    }

    pub fn read(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap()
    }

    /// Whether the active files are exactly those from before the import.
    pub fn is_unchanged(&self) -> bool {
        CURRENT
            .iter()
            .all(|(name, contents)| self.read(name) == *contents)
    }

    /// The key in the active key file.
    pub fn active_key(&self) -> DatabaseKey {
        load_or_create_database_key(
            &database_key_path(&self.database),
            &KeyFileSealer(&*self.sealer),
        )
        .unwrap()
    }

    pub fn names(&self) -> Vec<String> {
        names_in(self.folder.path())
    }

    pub fn staged(&self) -> Vec<String> {
        let mut names = self.names();
        names.retain(|name| name.contains(".import-"));
        names
    }

    pub fn setup(&self, shell: &Arc<FakeShell>) -> Setup {
        Setup {
            options: DatabaseImportOptions {
                database: self.database.clone(),
                is_development: false,
                is_demo: false,
            },
            sealer: self.sealer.clone(),
            shell: Arc::clone(shell),
            events: Arc::new(|_: KisaEvent| {}),
            files: Files::default(),
            prepare: Box::new(|_, _, _, _| Ok(())),
        }
    }

    /// An import whose copy waits for a restart, as the user who answered Later leaves it.
    pub async fn stage(&self) -> DatabaseImport {
        let import = self.setup(&FakeShell::answering(false)).build();
        let session = self.choose_files(&import).await;
        import.import(&session).await.unwrap();

        import
    }

    pub async fn choose_files(&self, import: &DatabaseImport) -> ImportSessionId {
        let session = import.begin().unwrap();
        for (kind, path) in [
            (ImportFileKind::Database, &self.source),
            (ImportFileKind::RecoveryKey, &self.recovery_key),
        ] {
            import
                .attach_file(&session, kind, user_file(path))
                .await
                .unwrap();
        }

        session
    }
}

pub struct Setup {
    pub options: DatabaseImportOptions,
    pub sealer: Arc<dyn Sealer>,
    pub shell: Arc<FakeShell>,
    pub events: Arc<dyn EventSink>,
    pub files: Files,
    pub prepare: Box<Prepare>,
}

impl Setup {
    pub fn build(self) -> DatabaseImport {
        DatabaseImport::with(
            self.options,
            self.sealer,
            self.shell,
            self.events,
            self.files,
            self.prepare,
        )
    }
}

pub fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();

    names
}

pub fn recorder() -> (Arc<dyn EventSink>, Arc<Mutex<Vec<ImportProgress>>>) {
    let seen: Arc<Mutex<Vec<ImportProgress>>> = Arc::default();
    let events = Arc::clone(&seen);
    let sink = move |event: KisaEvent| match event {
        KisaEvent::DatabaseImportProgress(progress) => events.lock().unwrap().push(progress),
        _ => panic!("an import only tells of its progress"),
    };

    (Arc::new(sink), seen)
}
