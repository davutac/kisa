//! The whole app without its windows, over demo mode's servers, a temporary folder and a desktop
//! that answers as told.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use kisa_contracts::{
    AccountId, AccountSetupService, AppInfo, AppTheme, AttachmentPreviewService, ConfirmDialog,
    Done, KisaEvent, KisaService, MailboxPlace, NativeProgress, NotificationActivation,
    NotificationChoice, NotificationPort, NotificationTarget, OpenFileDialog, OsNotification,
    Reply, SaveFileDialog, ShellPort, StartupReply, Subscription, ThreadKey, ThreadPageRequest,
    ThreadSummary, UserFile, WindowId,
};
use kisa_demo::{Demo, MemoryServer};
use kisa_electron::SharedMailbox;
use kisa_mail::Fut;
use kisa_net::{HttpsClient, Tls};
use kisa_secrets::{MemoryKeyStore, Vault};
use kisa_services::brands::BrandSource;
use kisa_services::{Kisa, KisaParts, LoginItem, LoginItemFailed, World};
use kisa_settings::{AppSettingsFile, FileWriter};
use tempfile::TempDir;
use tokio::runtime::Handle;
use tokio::sync::{Notify, oneshot};
use zeroize::Zeroizing;

pub const WINDOW: WindowId = WindowId(1);
pub const STUDIO: &str = "maya@fernhill.example";
pub const GMAIL: &str = "maya.lindqvist@gmail.example";

pub struct App {
    pub desktop: Arc<Desktop>,
    pub events: Arc<Events>,
    pub kisa: Kisa,
    pub profile: Arc<Profile>,
    _subscription: Subscription,
}

/// What outlives a run of the app.
pub struct Profile {
    pub demo: Demo,
    pub directory: TempDir,
    shared_mailbox: Option<Arc<SharedMailbox>>,
    user_data: PathBuf,
    vault: Arc<dyn Vault>,
}

impl Profile {
    fn own() -> Self {
        let directory = tempfile::tempdir().expect("a folder");

        Self {
            demo: Demo::start(kisa_db::system_clock()()),
            shared_mailbox: None,
            user_data: directory.path().to_owned(),
            vault: Arc::new(MemoryKeyStore::default()),
            directory,
        }
    }

    /// Opens the mailbox in the Electron app's folder, `kisa`.
    pub fn sharing(directory: TempDir, vault: Arc<dyn Vault>) -> Self {
        let own = directory.path().join("own");
        let shared = SharedMailbox::find(directory.path(), &own, || {}).expect("a mailbox");

        Self {
            demo: Demo::start(kisa_db::system_clock()()),
            user_data: shared.folder().to_owned(),
            shared_mailbox: Some(Arc::new(shared)),
            vault,
            directory,
        }
    }

    pub fn shared(&self) -> &SharedMailbox {
        self.shared_mailbox.as_ref().expect("a shared mailbox")
    }
}

impl App {
    pub async fn start() -> Self {
        let app = Self::open(Arc::new(Profile::own()));

        assert!(
            matches!(app.start_app().await, StartupReply::Ready { .. }),
            "the app starts"
        );

        app
    }

    pub fn open(profile: Arc<Profile>) -> Self {
        let desktop = Arc::new(Desktop::default());
        let events = Arc::new(Events::default());
        let user_data = profile.user_data.clone();
        let servers = Arc::new(profile.demo.servers.clone());
        let kisa = Kisa::new(KisaParts {
            app_settings: Arc::new(AppSettingsFile::open(
                user_data.join("app-settings.json"),
                FileWriter::start().expect("a thread"),
            )),
            info: AppInfo {
                version: "1.0.0".to_owned(),
                rune_revision: "test".to_owned(),
            },
            login_item: Arc::new(NoLoginItem),
            notifications: Arc::clone(&desktop) as _,
            runtime: Handle::current(),
            shell: Arc::clone(&desktop) as _,
            updates: None,
            world: World {
                app_version: "1.0.0".to_owned(),
                brands: Arc::new(NoBrands),
                demo_accounts: Some(profile.demo.accounts.clone()),
                https: HttpsClient::new(&Tls::system().expect("certificates")).expect("a client"),
                imap: Arc::clone(&servers) as _,
                is_development: false,
                is_online: Arc::new(|| true),
                shared_mailbox: profile.shared_mailbox.clone(),
                microsoft: None,
                smtp: Arc::clone(&servers) as _,
                smtp_sign_in: servers,
                user_data,
                vault: Arc::clone(&profile.vault),
            },
        });
        let subscription = kisa.subscribe(Arc::clone(&events) as _);

        Self {
            desktop,
            events,
            kisa,
            profile,
            _subscription: subscription,
        }
    }

    pub async fn start_app(&self) -> StartupReply {
        let (sender, receiver) = oneshot::channel();
        self.kisa.start_app(Box::new(move |reply| {
            let _ = sender.send(reply);
        }));

        receiver.await.expect("it answers")
    }

    pub fn server(&self, account: &str) -> &MemoryServer {
        self.profile
            .demo
            .servers
            .of(&account_id(account))
            .expect("a demo account")
    }

    /// Asks the service, as the UI does.
    pub async fn ask<T: Send + 'static>(&self, ask: impl FnOnce(&Kisa, Done<T>)) -> Reply<T> {
        let (sender, receiver) = oneshot::channel();
        ask(
            &self.kisa,
            Box::new(move |reply| {
                let _ = sender.send(reply);
            }),
        );

        receiver.await.expect("it answers")
    }

    pub async fn inbox(&self, account: &str) -> Vec<ThreadSummary> {
        self.place(account, None).await
    }

    pub async fn place(&self, account: &str, mailbox: Option<MailboxPlace>) -> Vec<ThreadSummary> {
        let request = ThreadPageRequest {
            account_ids: vec![account_id(account)],
            cursor: None,
            mailbox,
            unread_only: false,
        };

        self.ask(|kisa, done| kisa.list_cached_thread_page(request, done))
            .await
            .expect("the list loads")
            .threads
    }

    /// The conversation with this subject, once it is in the Inbox and `is_it` agrees.
    pub async fn thread(
        &self,
        account: &str,
        subject: &str,
        is_it: impl Fn(&ThreadSummary) -> bool,
    ) -> ThreadSummary {
        loop {
            let changed = self.events.changed.notified();
            let found = self
                .inbox(account)
                .await
                .into_iter()
                .find(|thread| thread.subject.ends_with(subject) && is_it(thread));

            if let Some(thread) = found {
                return thread;
            }

            changed.await;
        }
    }

    pub fn activate(&self, id: &str, choice: NotificationChoice, target: NotificationTarget) {
        self.kisa
            .notification_listener()
            .activated(NotificationActivation {
                id: id.to_owned(),
                choice,
                target: Some(target),
            });
    }
}

pub fn account_id(account: &str) -> AccountId {
    AccountId::new(account).expect("an account id")
}

pub fn key_of(thread: &ThreadSummary) -> ThreadKey {
    ThreadKey {
        account_id: thread.account_id.clone(),
        thread_id: thread.thread_id.clone(),
    }
}

#[derive(Default)]
pub struct Events {
    pub changed: Notify,
    seen: Mutex<Vec<KisaEvent>>,
}

impl kisa_contracts::EventSink for Events {
    fn send(&self, event: KisaEvent) {
        self.seen.lock().expect("no panic").push(event);
        self.changed.notify_waiters();
    }
}

impl Events {
    pub fn seen(&self) -> Vec<KisaEvent> {
        self.seen.lock().expect("no panic").clone()
    }
}

struct NoBrands;

impl BrandSource for NoBrands {
    fn records<'a>(&'a self, _: &'a str) -> Fut<'a, Option<Vec<String>>> {
        Box::pin(async { None })
    }

    fn download<'a>(&'a self, _: &'a str) -> Fut<'a, Option<Vec<u8>>> {
        Box::pin(async { None })
    }
}

struct NoLoginItem;

impl LoginItem for NoLoginItem {
    fn is_supported(&self) -> bool {
        false
    }

    fn read(&self) -> Result<kisa_contracts::LoginItemSettings, LoginItemFailed> {
        Err(LoginItemFailed)
    }

    fn set(&self, _: bool) -> Result<kisa_contracts::LoginItemSettings, LoginItemFailed> {
        Err(LoginItemFailed)
    }
}

/// Records what is asked of it.
#[derive(Default)]
pub struct Desktop {
    pub asked: Notify,
    state: Mutex<DesktopState>,
}

#[derive(Default)]
pub struct DesktopState {
    pub closed_notifications: Vec<String>,
    pub copied: Vec<String>,
    pub focused_main: usize,
    pub is_main_visible: bool,
    pub notifications: Vec<OsNotification>,
    pub opened_threads: Vec<ThreadKey>,
    pub refuses_copies: bool,
    pub refuses_windows: bool,
    pub save_to: Option<PathBuf>,
}

impl Desktop {
    pub fn state(&self) -> MutexGuard<'_, DesktopState> {
        self.state.lock().expect("no panic")
    }

    /// Waits until what was asked of the desktop is so.
    pub async fn until(&self, is_so: impl Fn(&DesktopState) -> bool) {
        loop {
            let asked = self.asked.notified();

            if is_so(&self.state()) {
                return;
            }

            asked.await;
        }
    }

    fn change(&self, change: impl FnOnce(&mut DesktopState)) {
        change(&mut self.state());
        self.asked.notify_waiters();
    }
}

impl NotificationPort for Desktop {
    fn is_supported(&self) -> bool {
        true
    }

    fn show(&self, notification: OsNotification) -> bool {
        self.change(|state| state.notifications.push(notification));

        true
    }

    fn close(&self, ids: &[String]) {
        self.change(|state| state.closed_notifications.extend_from_slice(ids));
    }
}

impl ShellPort for Desktop {
    fn open_thread_window(&self, key: ThreadKey, done: Done<()>) {
        let is_refused = self.state().refuses_windows;
        self.change(|state| state.opened_threads.push(key));
        done(if is_refused {
            Err("private failure".into())
        } else {
            Ok(())
        });
    }

    fn open_attachment_preview(
        &self,
        _: String,
        _: Arc<dyn AttachmentPreviewService>,
        done: Done<()>,
    ) {
        done(Ok(()));
    }

    fn open_account_setup(&self, _: Arc<dyn AccountSetupService>, done: Done<()>) {
        done(Ok(()));
    }

    fn focus_account_setup(&self) {}

    fn close_account_setup(&self) {}

    fn focus_main_window(&self) {
        self.change(|state| state.focused_main += 1);
    }

    fn is_main_window_visible(&self) -> bool {
        self.state().is_main_visible
    }

    fn set_unread_badge(&self, _: u32) {}

    fn set_index_progress(&self, _: NativeProgress) {}

    fn set_tray(&self, _: bool) {}

    fn set_theme(&self, _: AppTheme) {}

    fn copy_text(&self, text: Zeroizing<String>, done: Done<()>) {
        if self.state().refuses_copies {
            return done(Err("private clipboard error".into()));
        }

        self.change(|state| state.copied.push(text.to_string()));
        done(Ok(()));
    }

    fn open_external(&self, _: &str) -> bool {
        false
    }

    fn choose_save_path(&self, _: SaveFileDialog, done: Done<Option<PathBuf>>) {
        let path = self.state().save_to.clone();
        done(Ok(path));
    }

    fn choose_file(&self, _: OpenFileDialog, done: Done<Option<UserFile>>) {
        done(Ok(None));
    }

    fn confirm(&self, _: ConfirmDialog, done: Done<bool>) {
        done(Ok(false));
    }

    fn show_startup_notice(&self, _: &str, _: &str) {}

    fn relaunch(&self) {}

    fn quit(&self) {}
}
