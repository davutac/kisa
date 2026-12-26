//! [`KisaService`] over the real app: each method hands its request to the part that does it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use futures::FutureExt;
use futures::future::{BoxFuture, Shared};
use kisa_ai::StyleLearned;
use kisa_contracts::{
    Account, AccountId, AccountSettings, AccountSettingsUpdate, AiAnswer, AiCleanupRequest,
    AiEmailRequest, AiProviderStatus, AiQuestion, AiQuestionId, AiReplyRequest, AiSettings,
    AiThreadSummary, AiWrittenDraft, AiWrittenReply, AppInfo, AppSettings, AppTheme,
    AttachmentRequest, BulkRequest, BulkResult, CancelOutcome, DisplayName, Done, DoneBare, Draft,
    DraftAttachment, DraftDiscard, DraftId, DraftInput, EventSink, ImageBytes, ImportFileKind,
    ImportSessionId, ImportStatus, IndexProgress, KisaEvent, KisaService, Label, LabelCatalog,
    LabelId, LabelUpdate, LearnStylesRequest, LoginItemSettings, MAX_STYLE_EMAILS, MailThread,
    NewLabel, NotificationListener, NotificationPort, ReferenceId, Reply, SaveOutcome,
    ScheduleRequest, ScheduledAttention, ScheduledEditAction, ScheduledEditResult,
    ScheduledEditSession, ScheduledKey, ScheduledPage, ScheduledPageRequest, ScheduledSummary,
    SearchRequest, SearchResults, SendResult, SenderSuggestion, SenderSuggestionRequest,
    SentMailCount, ShellPort, SignatureAssetId, SignaturePreview, SignatureVariant,
    StagedSignatureImage, StartupReply, StyleLessonId, Subscription, Template, TemplateId,
    TemplateInput, ThreadKey, ThreadLoadRequest, ThreadPage, ThreadPageRequest, TrustedImageSender,
    UnreadCounts, UnreadLabels, UpdateStatus, UserFile, WindowId, WritingStyle, WritingStyleId,
    WritingStyleInput, fallback, validate_attachment_count, validate_scheduled_scope,
};
use kisa_engine::{EngineError, SyncSource};
use kisa_import::export_recovery_key;
use kisa_settings::{
    AppSettingsFile, LearnedStyle, StyleTarget, load_ai_settings, save_ai_settings,
};
use kisa_store::reads::count_sent_messages;
use kisa_updates::{UpdateBackend, Updates};
use tokio::runtime::Handle;
use tokio::task::{JoinHandle, spawn_blocking};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;
use tokio_util::task::task_tracker::TrackedFuture;

use crate::events::Events;
use crate::notifications::{Notifications, NotificationsParts};
use crate::running::{Before, Running, World, legacy_database};

/// Whether Kisa opens when the user signs in to the computer. May block.
pub trait LoginItem: Send + Sync {
    fn is_supported(&self) -> bool;
    fn read(&self) -> Result<LoginItemSettings, LoginItemFailed>;
    fn set(&self, open_at_login: bool) -> Result<LoginItemSettings, LoginItemFailed>;
}

/// Why does not matter to the user.
#[derive(Clone, Copy, Debug)]
pub struct LoginItemFailed;

pub struct KisaParts {
    pub app_settings: Arc<AppSettingsFile>,
    pub info: AppInfo,
    pub login_item: Arc<dyn LoginItem>,
    pub notifications: Arc<dyn NotificationPort>,
    /// Everything the app does runs here, away from the UI thread.
    pub runtime: Handle,
    pub shell: Arc<dyn ShellPort>,
    /// `None` when this build cannot update itself.
    pub updates: Option<Arc<dyn UpdateBackend>>,
    pub world: World,
}

/// The app behind the UI. Clones are the same app.
#[derive(Clone)]
pub struct Kisa(Arc<Inner>);

struct Inner {
    before: Arc<Before>,
    events: Arc<Events>,
    info: AppInfo,
    is_quitting: AtomicBool,
    /// What the user wrote or decided and is not stored yet.
    kept: TaskTracker,
    login_item: Arc<dyn LoginItem>,
    running: OnceLock<Running>,
    runtime: Handle,
    /// The start under way or done. A failed one is taken out, so that it can be tried again.
    start: Mutex<Option<Shared<BoxFuture<'static, StartupReply>>>>,
    update_checks: Mutex<Option<JoinHandle<()>>>,
    updates: Arc<Updates>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Kisa {
    /// Does nothing until [`start_app`](KisaService::start_app).
    pub fn new(parts: KisaParts) -> Self {
        let events = Arc::new(Events::new(Arc::clone(&parts.shell)));
        let sink = Arc::clone(&events) as Arc<dyn EventSink>;
        let notifications = Notifications::new(NotificationsParts {
            events: Arc::clone(&sink),
            port: parts.notifications,
            runtime: parts.runtime.clone(),
            shell: Arc::clone(&parts.shell),
        });

        Self(Arc::new(Inner {
            info: parts.info,
            is_quitting: AtomicBool::new(false),
            kept: TaskTracker::new(),
            login_item: parts.login_item,
            running: OnceLock::new(),
            runtime: parts.runtime,
            start: Mutex::default(),
            update_checks: Mutex::default(),
            updates: Arc::new(Updates::new(parts.updates, Arc::clone(&sink))),
            before: Arc::new(Before {
                app_settings: parts.app_settings,
                events: sink,
                notifications,
                shell: parts.shell,
                windows: Arc::default(),
                world: parts.world,
            }),
            events,
        }))
    }

    /// Hears what the user does with notifications, from the moment the app starts.
    pub fn notification_listener(&self) -> Arc<dyn NotificationListener> {
        Arc::new(self.0.before.notifications.clone())
    }

    /// The user came back to Kisa: looks for new mail, now and then.
    pub fn focused(&self) {
        if let Some(running) = self.0.running.get() {
            let _on_runtime = self.0.runtime.enter();
            running.engine.sync_on_focus();
        }
    }

    /// Connections do not survive sleep, and what was due meanwhile goes out now.
    pub fn computer_woke(&self) {
        if let Some(running) = self.0.running.get() {
            let _on_runtime = self.0.runtime.enter();
            running.engine.computer_woke();
            running.scheduled.wake();
        }
    }

    /// The computer can reach the internet again.
    pub fn came_online(&self) {
        if let Some(running) = self.0.running.get() {
            let _on_runtime = self.0.runtime.enter();
            running.engine.came_online();
            running.scheduled.wake();
        }
    }

    /// The user asked for new mail in every account. This also tries refused sign-ins again.
    pub fn check_mail(&self) {
        if let Some(running) = self.0.running.get() {
            let _on_runtime = self.0.runtime.enter();
            running.engine.request_sync(None, SyncSource::User);
        }
    }

    /// Says goodbye in the windows. Follow it with [`shut_down`](Self::shut_down).
    pub fn begin_quit(&self) {
        if !self.0.is_quitting.swap(true, Ordering::SeqCst) {
            self.0.events.send(KisaEvent::AppClosing);
            self.0.before.shell.set_tray(false);
        }
    }

    /// Finishes what must not be cut off, and closes the database. Each step has a time limit.
    pub async fn shut_down(&self) {
        self.begin_quit();

        if let Some(checks) = lock(&self.0.update_checks).take() {
            checks.abort();
        }

        let start = lock(&self.0.start).clone();

        if let Some(start) = start {
            start.await;
        }

        if let Some(running) = self.0.running.get() {
            // Only then can it be waited for. It goes on taking what still comes.
            self.0.kept.close();
            running.stop(self.0.kept.wait()).await;
        }
    }

    async fn start(&self) -> StartupReply {
        let inner = &self.0;

        if inner.is_quitting.load(Ordering::SeqCst) {
            return StartupReply::Failed {
                message: fallback::START_APP.to_owned(),
                reason: None,
                tag: None,
            };
        }

        match Running::start(&inner.before).await {
            Ok(running) => {
                // Nothing else sets it, and a start that succeeded is never run again.
                let _ = inner.running.set(running);
            }
            Err(failure) => {
                *lock(&inner.start) = None;
                return failure.into();
            }
        }

        let updates = Arc::clone(&inner.updates);
        *lock(&inner.update_checks) = Some(tokio::spawn(async move {
            updates.check_regularly().await;
        }));
        let world = &inner.before.world;
        let legacy = legacy_database(&world.user_data, world.is_development);

        StartupReply::Ready {
            app_settings: inner.before.app_settings.current(),
            legacy_database_notice: tokio::fs::try_exists(legacy).await.unwrap_or(false),
        }
    }

    /// Runs a call that needs the open database. Whatever happens, `done` is called.
    ///
    /// `work` runs at once and must not block: what takes a place in a line there, as changes to mail
    /// do, is in the order the user asked. What it gives runs beside other requests.
    fn ask<T, W, F>(&self, failed: &'static str, done: Done<T>, work: W)
    where
        T: Send + 'static,
        W: FnOnce(Kisa) -> F,
        F: Future<Output = Reply<T>> + Send + 'static,
    {
        let work = self.0.running.get().is_some().then(|| work(self.clone()));

        self.0.runtime.spawn(async move {
            let reply = match work {
                // In a task of its own, so that a panic there still gets an answer.
                Some(work) => tokio::spawn(work).await.unwrap_or_else(|_| {
                    tracing::error!(failed, "a request ended in a panic");

                    Err(failed.into())
                }),
                None => Err(failed.into()),
            };

            done(reply);
        });
    }

    /// As [`ask`](Self::ask), for what the user wrote or decided. Quitting waits until it is stored.
    fn ask_to_keep<T, W, F>(&self, failed: &'static str, done: Done<T>, work: W)
    where
        T: Send + 'static,
        W: FnOnce(Kisa) -> F,
        F: Future<Output = Reply<T>> + Send + 'static,
    {
        self.ask(failed, done, keeping(work));
    }

    /// As [`ask`](Self::ask), for a request that binds what it gets to a window.
    fn ask_for<T, W, F>(
        &self,
        owner: WindowId,
        closed: &'static str,
        failed: &'static str,
        done: Done<T>,
        work: W,
    ) where
        T: Send + 'static,
        W: FnOnce(Kisa) -> F,
        F: Future<Output = Reply<T>> + Send + 'static,
    {
        if self.0.before.windows.is_open(owner) {
            self.ask(failed, done, work);
        } else {
            self.0
                .runtime
                .spawn(async move { done(Err(closed.into())) });
        }
    }

    /// As [`ask_for`](Self::ask_for), for what is [kept](Self::ask_to_keep).
    fn ask_for_keeping<T, W, F>(
        &self,
        owner: WindowId,
        closed: &'static str,
        failed: &'static str,
        done: Done<T>,
        work: W,
    ) where
        T: Send + 'static,
        W: FnOnce(Kisa) -> F,
        F: Future<Output = Reply<T>> + Send + 'static,
    {
        self.ask_for(owner, closed, failed, done, move |kisa| {
            // The window may close, and its files still be needed for what it asked for.
            let held = kisa.running().outgoing.hold(owner);
            let work = keeping(work)(kisa);

            async move {
                let _held = held;

                work.await
            }
        });
    }

    /// Only for the work of [`ask`](Self::ask), which checks it.
    fn running(&self) -> &Running {
        self.0
            .running
            .get()
            .expect("a request is only answered once the app runs")
    }

    fn shell(&self) -> &Arc<dyn ShellPort> {
        &self.0.before.shell
    }

    fn undo_send(&self) -> kisa_contracts::UndoSendSeconds {
        self.0.before.app_settings.current().undo_send
    }
}

/// Has quitting wait for `work`, from the moment it is asked for.
fn keeping<T, F: Future<Output = T> + Send + 'static>(
    work: impl FnOnce(Kisa) -> F,
) -> impl FnOnce(Kisa) -> TrackedFuture<F> {
    |kisa| {
        let kept = kisa.0.kept.clone();

        kept.track_future(work(kisa))
    }
}

/// What the engine said, in the user's words, or `failed` when it has none for them.
fn told<T>(result: Result<T, EngineError>, failed: &'static str) -> Reply<T> {
    result.map_err(|error| {
        tracing::warn!(%error, failed);

        error.to_user_error(failed)
    })
}

impl KisaService for Kisa {
    fn subscribe(&self, sink: Arc<dyn EventSink>) -> Subscription {
        self.0.events.subscribe(sink)
    }

    fn window_closed(&self, window: WindowId) {
        self.0.before.windows.close(window);
        self.0.before.notifications.set_ready(window, false);

        if let Some(running) = self.0.running.get() {
            running.outgoing.window_closed(window);
            running.account_settings.window_closed(window);
        }
    }

    // ------------------------------------------------------------ App

    fn start_app(&self, done: DoneBare<StartupReply>) {
        let start = {
            let mut start = lock(&self.0.start);

            start
                .get_or_insert_with(|| {
                    let kisa = self.clone();
                    let start = self.0.runtime.spawn(async move { kisa.start().await });
                    let kisa = self.clone();

                    async move {
                        start.await.unwrap_or_else(|_| {
                            *lock(&kisa.0.start) = None;

                            StartupReply::Failed {
                                message: fallback::START_APP.to_owned(),
                                reason: None,
                                tag: None,
                            }
                        })
                    }
                    .boxed()
                    .shared()
                })
                .clone()
        };

        self.0.runtime.spawn(async move { done(start.await) });
    }

    fn app_info(&self) -> AppInfo {
        self.0.info.clone()
    }

    fn launch_at_login_supported(&self) -> bool {
        self.0.login_item.is_supported()
    }

    fn set_app_settings(&self, settings: AppSettings, done: Done<AppSettings>) {
        let file = &self.0.before.app_settings;
        let had_tray = file.current().run_in_background;
        file.set(settings.clone());

        if settings.run_in_background != had_tray {
            self.shell().set_tray(settings.run_in_background);
        }

        self.0.runtime.spawn(async move { done(Ok(settings)) });
    }

    fn set_app_theme(&self, theme: AppTheme, done: Done<()>) {
        self.shell().set_theme(theme);
        self.0.runtime.spawn(async move { done(Ok(())) });
    }

    fn open_thread_window(&self, key: ThreadKey, done: Done<()>) {
        self.shell().open_thread_window(key, done);
    }

    fn login_item_settings(&self, done: Done<LoginItemSettings>) {
        self.ask(fallback::LOGIN_ITEM_SETTINGS, done, |kisa| async move {
            spawn_blocking(move || kisa.0.login_item.read())
                .await
                .unwrap_or(Err(LoginItemFailed))
                .map_err(|LoginItemFailed| fallback::LOGIN_ITEM_SETTINGS.into())
        });
    }

    fn set_login_item_settings(&self, open_at_login: bool, done: Done<LoginItemSettings>) {
        const FAILED: &str = fallback::SET_LOGIN_ITEM_SETTINGS;

        self.ask(FAILED, done, move |kisa| async move {
            spawn_blocking(move || kisa.0.login_item.set(open_at_login))
                .await
                .unwrap_or(Err(LoginItemFailed))
                .map_err(|LoginItemFailed| FAILED.into())
        });
    }

    // ------------------------------------------------------------ Accounts

    fn list_accounts(&self, done: Done<Vec<Account>>) {
        self.ask(fallback::LIST_ACCOUNTS, done, |kisa| async move {
            kisa.running().accounts.list().await
        });
    }

    fn disconnect_account(&self, account_id: AccountId, done: Done<Vec<Account>>) {
        self.ask(fallback::DISCONNECT_ACCOUNT, done, |kisa| async move {
            kisa.running().accounts.disconnect(account_id).await
        });
    }

    fn reorder_accounts(&self, account_ids: Vec<AccountId>, done: Done<()>) {
        self.ask(fallback::REORDER_ACCOUNTS, done, |kisa| async move {
            kisa.running().accounts.reorder(account_ids).await
        });
    }

    fn update_account_name(
        &self,
        account_id: AccountId,
        name: DisplayName,
        done: Done<Vec<Account>>,
    ) {
        self.ask(fallback::UPDATE_ACCOUNT_NAME, done, |kisa| async move {
            kisa.running().accounts.rename(account_id, name).await
        });
    }

    fn open_account_setup(&self, done: Done<()>) {
        self.ask(fallback::OPEN_ACCOUNT_SETUP, done, |kisa| async move {
            kisa.running().setups.open().await
        });
    }

    fn open_account_sign_in(&self, account_id: AccountId, done: Done<()>) {
        self.ask(fallback::OPEN_ACCOUNT_SIGN_IN, done, |kisa| async move {
            kisa.running().setups.open_sign_in(account_id).await
        });
    }

    // ------------------------------------------------------------ Reading mail

    fn list_cached_thread_page(&self, request: ThreadPageRequest, done: Done<ThreadPage>) {
        const FAILED: &str = fallback::LIST_CACHED_THREAD_PAGE;

        self.ask(FAILED, done, |kisa| async move {
            request.validate().map_err(|_| FAILED)?;
            told(kisa.running().engine.thread_page(request).await, FAILED)
        });
    }

    fn load_thread(&self, request: ThreadLoadRequest, done: Done<MailThread>) {
        const FAILED: &str = fallback::LOAD_THREAD;

        self.ask(FAILED, done, |kisa| async move {
            told(kisa.running().engine.load_thread(request).await, FAILED)
        });
    }

    fn peek_thread(&self, key: ThreadKey, done: Done<Option<MailThread>>) {
        const FAILED: &str = fallback::LOAD_THREAD;

        self.ask(FAILED, done, |kisa| async move {
            told(kisa.running().engine.peek_thread(key).await, FAILED)
        });
    }

    fn search_mail(&self, request: SearchRequest, done: Done<SearchResults>) {
        const FAILED: &str = fallback::SEARCH_MAIL;

        self.ask(FAILED, done, |kisa| async move {
            request.validate().map_err(|_| FAILED)?;
            told(kisa.running().engine.search(request).await, FAILED)
        });
    }

    fn list_senders(&self, request: SenderSuggestionRequest, done: Done<Vec<SenderSuggestion>>) {
        const FAILED: &str = fallback::LIST_SENDERS;

        self.ask(FAILED, done, |kisa| async move {
            told(kisa.running().engine.suggest_senders(request).await, FAILED)
        });
    }

    fn unread_counts(&self, account_ids: Vec<AccountId>, done: Done<UnreadCounts>) {
        const FAILED: &str = fallback::UNREAD_COUNTS;

        self.ask(FAILED, done, |kisa| async move {
            told(
                kisa.running().engine.unread_counts(&account_ids).await,
                FAILED,
            )
        });
    }

    fn unread_labels(&self, account_ids: Vec<AccountId>, done: Done<UnreadLabels>) {
        const FAILED: &str = fallback::UNREAD_LABELS;

        self.ask(FAILED, done, |kisa| async move {
            told(
                kisa.running().engine.unread_labels(&account_ids).await,
                FAILED,
            )
        });
    }

    fn list_labels(&self, account_id: AccountId, done: Done<LabelCatalog>) {
        const FAILED: &str = fallback::LIST_LABELS;

        self.ask(FAILED, done, |kisa| async move {
            told(kisa.running().engine.list_labels(&account_id).await, FAILED)
        });
    }

    fn sync_labels(&self, account_id: AccountId, done: Done<LabelCatalog>) {
        const FAILED: &str = fallback::SYNC_LABELS;

        self.ask(FAILED, done, |kisa| async move {
            told(kisa.running().engine.sync_labels(&account_id).await, FAILED)
        });
    }

    fn sync_status(&self, done: DoneBare<Vec<AccountId>>) {
        let kisa = self.clone();
        self.0.runtime.spawn(async move {
            done(
                kisa.0
                    .running
                    .get()
                    .map(|running| running.engine.sync_status())
                    .unwrap_or_default(),
            );
        });
    }

    fn index_progress(&self, done: DoneBare<Vec<IndexProgress>>) {
        let kisa = self.clone();
        self.0.runtime.spawn(async move {
            done(
                kisa.0
                    .running
                    .get()
                    .map(|running| running.engine.index_progress())
                    .unwrap_or_default(),
            );
        });
    }

    fn list_trusted_image_senders(&self, done: Done<Vec<TrustedImageSender>>) {
        const FAILED: &str = fallback::LIST_TRUSTED_IMAGE_SENDERS;

        self.ask(FAILED, done, |kisa| async move {
            told(kisa.running().engine.trusted_image_senders().await, FAILED)
        });
    }

    // ------------------------------------------------------------ Changing mail

    fn set_thread_read_state(&self, key: ThreadKey, is_unread: bool, done: Done<()>) {
        const FAILED: &str = fallback::SET_THREAD_READ_STATE;

        self.ask(FAILED, done, move |kisa| {
            let set = kisa.running().engine.set_thread_read(&key, !is_unread);

            async move { told(set.await, FAILED) }
        });
    }

    fn set_thread_label(&self, key: ThreadKey, label_id: LabelId, applied: bool, done: Done<()>) {
        const FAILED: &str = fallback::SET_THREAD_LABEL;

        self.ask(FAILED, done, move |kisa| {
            let engine = &kisa.running().engine;
            let set = engine.set_thread_label(&key, label_id, applied);

            async move { told(set.await, FAILED) }
        });
    }

    fn bulk_mutate_threads(&self, request: BulkRequest, done: Done<BulkResult>) {
        const FAILED: &str = fallback::BULK_MUTATE_THREADS;

        self.ask(FAILED, done, |kisa| {
            let changed = kisa.running().engine.bulk_mutate_threads(request);

            async move { told(changed.await, FAILED) }
        });
    }

    fn trash_thread(&self, key: ThreadKey, done: Done<()>) {
        const FAILED: &str = fallback::TRASH_THREAD;

        self.ask(FAILED, done, |kisa| {
            let changed = kisa.running().engine.trash_thread(&key);

            async move { told(changed.await, FAILED) }
        });
    }

    fn delete_thread_forever(&self, key: ThreadKey, done: Done<()>) {
        const FAILED: &str = fallback::DELETE_THREAD_FOREVER;

        self.ask(FAILED, done, |kisa| {
            let changed = kisa.running().engine.delete_thread_forever(&key);

            async move { told(changed.await, FAILED) }
        });
    }

    fn mark_thread_not_spam(&self, key: ThreadKey, done: Done<()>) {
        const FAILED: &str = fallback::MARK_THREAD_NOT_SPAM;

        self.ask(FAILED, done, |kisa| {
            let changed = kisa.running().engine.mark_thread_not_spam(&key);

            async move { told(changed.await, FAILED) }
        });
    }

    fn report_thread_spam(&self, key: ThreadKey, done: Done<()>) {
        const FAILED: &str = fallback::REPORT_THREAD_SPAM;

        self.ask(FAILED, done, |kisa| {
            let changed = kisa.running().engine.report_thread_spam(&key);

            async move { told(changed.await, FAILED) }
        });
    }

    fn create_label(&self, label: NewLabel, done: Done<Label>) {
        const FAILED: &str = fallback::CREATE_LABEL;

        self.ask(FAILED, done, |kisa| async move {
            label.validate().map_err(|_| FAILED)?;
            told(kisa.running().engine.create_label(label).await, FAILED)
        });
    }

    fn update_label(&self, update: LabelUpdate, done: Done<Label>) {
        const FAILED: &str = fallback::UPDATE_LABEL;

        self.ask(FAILED, done, |kisa| async move {
            update.validate().map_err(|_| FAILED)?;
            told(kisa.running().engine.update_label(update).await, FAILED)
        });
    }

    fn delete_label(&self, account_id: AccountId, label_id: LabelId, done: Done<()>) {
        const FAILED: &str = fallback::DELETE_LABEL;

        self.ask(FAILED, done, |kisa| async move {
            let engine = &kisa.running().engine;
            told(engine.delete_label(&account_id, label_id).await, FAILED)
        });
    }

    fn trust_image_sender(&self, sender: TrustedImageSender, done: Done<Vec<TrustedImageSender>>) {
        const FAILED: &str = fallback::TRUST_IMAGE_SENDER;

        self.ask(FAILED, done, |kisa| async move {
            told(
                kisa.running().engine.trust_image_sender(&sender).await,
                FAILED,
            )
        });
    }

    fn copy_one_time_code(&self, key: ThreadKey, done: Done<()>) {
        const FAILED: &str = fallback::COPY_ONE_TIME_CODE;

        self.ask(FAILED, done, |kisa| async move {
            told(kisa.running().engine.copy_one_time_code(&key).await, FAILED)
        });
    }

    fn reindex_mail(&self, account_id: AccountId, done: Done<()>) {
        self.ask(fallback::REINDEX_MAIL, done, |kisa| async move {
            kisa.running()
                .engine
                .request_sync(Some(&account_id), SyncSource::User);

            Ok(())
        });
    }

    // ------------------------------------------------------------ Attachments

    fn authorize_outgoing_attachments(
        &self,
        owner: WindowId,
        files: Vec<UserFile>,
        done: Done<Vec<DraftAttachment>>,
    ) {
        const FAILED: &str = fallback::AUTHORIZE_OUTGOING_ATTACHMENTS;
        const CLOSED: &str = fallback::ATTACHMENT_SELECTION_UNAVAILABLE;

        self.ask_for(owner, CLOSED, FAILED, done, move |kisa| async move {
            validate_attachment_count(files.len()).map_err(|_| FAILED)?;
            let outgoing = Arc::clone(&kisa.running().outgoing);

            off_thread(FAILED, move || {
                outgoing
                    .authorize(owner, &files)
                    .map_err(|error| error.into_user_error(FAILED))
            })
            .await
        });
    }

    fn load_outgoing_inline_image_preview(
        &self,
        owner: WindowId,
        reference_id: ReferenceId,
        done: Done<ImageBytes>,
    ) {
        const FAILED: &str = fallback::LOAD_OUTGOING_INLINE_IMAGE_PREVIEW;
        const CLOSED: &str = fallback::INLINE_IMAGE_PREVIEW_UNAVAILABLE;

        self.ask_for(owner, CLOSED, FAILED, done, move |kisa| async move {
            let outgoing = Arc::clone(&kisa.running().outgoing);

            off_thread(FAILED, move || {
                outgoing
                    .inline_image_preview(owner, &reference_id)
                    .map_err(|error| error.into_user_error(FAILED))
            })
            .await
        });
    }

    fn open_attachment_preview(&self, request: AttachmentRequest, done: Done<()>) {
        self.ask(fallback::OPEN_ATTACHMENT_PREVIEW, done, |kisa| async move {
            kisa.running().attachments.open_preview(request).await
        });
    }

    fn save_attachment(
        &self,
        owner: WindowId,
        request: AttachmentRequest,
        done: Done<SaveOutcome>,
    ) {
        const FAILED: &str = fallback::SAVE_ATTACHMENT;
        const CLOSED: &str = fallback::SAVE_DIALOG_UNAVAILABLE;

        self.ask_for(owner, CLOSED, FAILED, done, move |kisa| async move {
            kisa.running().attachments.save(owner, request).await
        });
    }

    // ------------------------------------------------------------ Drafts and sending

    fn list_stashed_drafts(
        &self,
        owner: WindowId,
        account_ids: Vec<AccountId>,
        done: Done<Vec<Draft>>,
    ) {
        const FAILED: &str = fallback::LIST_STASHED_DRAFTS;

        self.ask_for(
            owner,
            fallback::WINDOW_UNKNOWN,
            FAILED,
            done,
            move |kisa| async move {
                kisa.running()
                    .drafts
                    .list_stashed(owner, &account_ids)
                    .await
            },
        );
    }

    fn load_thread_draft(&self, owner: WindowId, key: ThreadKey, done: Done<Option<Draft>>) {
        const FAILED: &str = fallback::LOAD_THREAD_DRAFT;

        self.ask_for(
            owner,
            fallback::WINDOW_UNKNOWN,
            FAILED,
            done,
            move |kisa| async move { kisa.running().drafts.load_for_thread(owner, &key).await },
        );
    }

    fn save_draft(&self, owner: WindowId, input: DraftInput, done: Done<Draft>) {
        const FAILED: &str = fallback::SAVE_DRAFT;

        self.ask_for_keeping(
            owner,
            fallback::WINDOW_UNKNOWN,
            FAILED,
            done,
            move |kisa| async move {
                input.validate().map_err(|_| FAILED)?;
                kisa.running().drafts.save(owner, input).await
            },
        );
    }

    fn discard_draft(&self, request: DraftDiscard, done: Done<()>) {
        self.ask_to_keep(fallback::DISCARD_DRAFT, done, |kisa| async move {
            kisa.running().drafts.discard(&request).await
        });
    }

    fn send_draft(&self, owner: WindowId, draft: DraftInput, done: Done<SendResult>) {
        const FAILED: &str = fallback::SEND_MESSAGE;

        self.ask_for(owner, fallback::WINDOW_UNKNOWN, FAILED, done, move |kisa| {
            let sent = draft.validate().map_err(|_| FAILED).map(|()| {
                let undo = kisa.undo_send();

                kisa.running().scheduled.send(owner, draft, undo)
            });

            async move { sent?.await }
        });
    }

    fn cancel_send(
        &self,
        owner: WindowId,
        account_id: AccountId,
        draft_id: DraftId,
        done: Done<CancelOutcome>,
    ) {
        const FAILED: &str = fallback::CANCEL_SEND;

        self.ask_for_keeping(owner, fallback::WINDOW_UNKNOWN, FAILED, done, move |kisa| {
            let key = ScheduledKey {
                account_id,
                draft_id,
            };

            kisa.running().scheduled.cancel_send(owner, &key)
        });
    }

    // ------------------------------------------------------------ Scheduled mail

    fn list_scheduled_mail_page(&self, request: ScheduledPageRequest, done: Done<ScheduledPage>) {
        const FAILED: &str = fallback::LIST_SCHEDULED_MAIL_PAGE;

        self.ask(FAILED, done, |kisa| async move {
            request.validate().map_err(|_| FAILED)?;
            kisa.running().scheduled.list_page(&request).await
        });
    }

    fn scheduled_mail_attention_count(
        &self,
        account_ids: Vec<AccountId>,
        done: Done<ScheduledAttention>,
    ) {
        const FAILED: &str = fallback::SCHEDULED_MAIL_ATTENTION_COUNT;

        self.ask(FAILED, done, |kisa| async move {
            validate_scheduled_scope(&account_ids).map_err(|_| FAILED)?;
            kisa.running().scheduled.attention(&account_ids).await
        });
    }

    fn schedule_mail(
        &self,
        owner: WindowId,
        request: ScheduleRequest,
        done: Done<ScheduledSummary>,
    ) {
        const FAILED: &str = fallback::SCHEDULE_MAIL;

        self.ask_for_keeping(
            owner,
            fallback::WINDOW_UNKNOWN,
            FAILED,
            done,
            move |kisa| async move {
                request.validate().map_err(|_| FAILED)?;
                kisa.running().scheduled.schedule(owner, request).await
            },
        );
    }

    fn begin_scheduled_mail_edit(
        &self,
        owner: WindowId,
        key: ScheduledKey,
        done: Done<ScheduledEditSession>,
    ) {
        const FAILED: &str = fallback::BEGIN_SCHEDULED_MAIL_EDIT;

        self.ask_for(
            owner,
            fallback::WINDOW_UNKNOWN,
            FAILED,
            done,
            move |kisa| async move { kisa.running().scheduled.begin_edit(owner, &key).await },
        );
    }

    fn finish_scheduled_mail_edit(
        &self,
        owner: WindowId,
        key: ScheduledKey,
        action: ScheduledEditAction,
        done: Done<ScheduledEditResult>,
    ) {
        const FAILED: &str = fallback::FINISH_SCHEDULED_MAIL_EDIT;

        self.ask_for_keeping(
            owner,
            fallback::WINDOW_UNKNOWN,
            FAILED,
            done,
            move |kisa| async move {
                kisa.running()
                    .scheduled
                    .finish_edit(owner, &key, action)
                    .await
            },
        );
    }

    fn cancel_scheduled_mail_to_stash(&self, key: ScheduledKey, done: Done<()>) {
        self.ask_to_keep(
            fallback::CANCEL_SCHEDULED_MAIL_TO_STASH,
            done,
            |kisa| async move { kisa.running().scheduled.cancel_to_stash(&key).await },
        );
    }

    fn discard_scheduled_mail(&self, key: ScheduledKey, done: Done<()>) {
        self.ask_to_keep(fallback::DISCARD_SCHEDULED_MAIL, done, |kisa| async move {
            kisa.running().scheduled.discard(&key).await
        });
    }

    fn send_scheduled_mail_now(
        &self,
        key: ScheduledKey,
        allow_possible_duplicate: bool,
        done: Done<()>,
    ) {
        self.ask_to_keep(
            fallback::SEND_SCHEDULED_MAIL_NOW,
            done,
            move |kisa| async move {
                kisa.running()
                    .scheduled
                    .send_now(&key, allow_possible_duplicate)
                    .await
            },
        );
    }

    fn set_scheduled_outcome_readiness(&self, owner: WindowId, ready: bool, done: Done<()>) {
        const FAILED: &str = fallback::SET_SCHEDULED_OUTCOME_READINESS;

        self.ask_for(owner, FAILED, FAILED, done, move |kisa| async move {
            kisa.0.before.notifications.set_ready(owner, ready);

            if ready {
                // It presents what nobody could be told of before.
                kisa.running().scheduled.wake();
            }

            Ok(())
        });
    }

    // ------------------------------------------------------------ Account settings, signatures

    fn list_account_settings(&self, done: Done<Vec<AccountSettings>>) {
        self.ask(fallback::LIST_ACCOUNT_SETTINGS, done, |kisa| async move {
            kisa.running().account_settings.list().await
        });
    }

    fn update_account_settings(
        &self,
        owner: WindowId,
        update: AccountSettingsUpdate,
        done: Done<Vec<AccountSettings>>,
    ) {
        const FAILED: &str = fallback::UPDATE_ACCOUNT_SETTINGS;

        self.ask_for(owner, FAILED, FAILED, done, move |kisa| async move {
            kisa.running().account_settings.update(owner, update).await
        });
    }

    fn stage_signature_image(
        &self,
        owner: WindowId,
        file: UserFile,
        done: Done<StagedSignatureImage>,
    ) {
        const FAILED: &str = fallback::STAGE_SIGNATURE_IMAGE;
        const CLOSED: &str = fallback::SIGNATURE_IMAGE_UPLOAD_UNAVAILABLE;

        self.ask_for(owner, CLOSED, FAILED, done, move |kisa| async move {
            kisa.running()
                .account_settings
                .stage_signature_image(owner, file)
                .await
        });
    }

    fn load_signature_image_preview(
        &self,
        account_id: AccountId,
        asset_id: SignatureAssetId,
        variant: SignatureVariant,
        done: Done<SignaturePreview>,
    ) {
        const FAILED: &str = fallback::LOAD_SIGNATURE_IMAGE_PREVIEW;

        self.ask(FAILED, done, move |kisa| async move {
            kisa.running()
                .account_settings
                .signature_image_preview(account_id, asset_id, variant)
                .await
        });
    }

    // ------------------------------------------------------------ Database key and import

    fn export_database_recovery_key(&self, done: Done<SaveOutcome>) {
        const FAILED: &str = fallback::EXPORT_DATABASE_RECOVERY_KEY;

        self.ask(FAILED, done, |kisa| async move {
            let key = kisa.running().key.clone();
            let is_development = kisa.0.before.world.is_development;

            export_recovery_key(kisa.shell().as_ref(), key, is_development).await
        });
    }

    fn begin_database_import(&self, done: Done<ImportSessionId>) {
        self.ask(fallback::BEGIN_DATABASE_IMPORT, done, |kisa| async move {
            kisa.running().import.begin()
        });
    }

    fn cancel_database_import(&self, session: ImportSessionId, done: Done<()>) {
        self.ask(fallback::CANCEL_DATABASE_IMPORT, done, |kisa| async move {
            kisa.running().import.cancel(&session);

            Ok(())
        });
    }

    fn select_database_import_file(
        &self,
        session: ImportSessionId,
        kind: ImportFileKind,
        done: Done<Option<String>>,
    ) {
        const FAILED: &str = fallback::SELECT_DATABASE_IMPORT_FILE;

        self.ask(FAILED, done, move |kisa| async move {
            kisa.running().import.select_file(&session, kind).await
        });
    }

    fn drop_database_import_file(
        &self,
        session: ImportSessionId,
        kind: ImportFileKind,
        file: UserFile,
        done: Done<Option<String>>,
    ) {
        const FAILED: &str = fallback::DROP_DATABASE_IMPORT_FILE;

        self.ask(FAILED, done, move |kisa| async move {
            kisa.running()
                .import
                .attach_file(&session, kind, file)
                .await
        });
    }

    fn import_database(&self, session: ImportSessionId, done: Done<()>) {
        self.ask(fallback::IMPORT_DATABASE, done, |kisa| async move {
            kisa.running().import.import(&session).await
        });
    }

    fn database_import_status(&self, done: Done<ImportStatus>) {
        self.ask(fallback::DATABASE_IMPORT_STATUS, done, |kisa| async move {
            kisa.running().import.status().await
        });
    }

    fn discard_database_import(&self, done: Done<()>) {
        self.ask(fallback::DISCARD_DATABASE_IMPORT, done, |kisa| async move {
            kisa.running().import.discard().await
        });
    }

    fn restart_for_database_import(&self, done: Done<()>) {
        const FAILED: &str = fallback::RESTART_FOR_DATABASE_IMPORT;

        self.ask(FAILED, done, |kisa| async move {
            kisa.running().import.restart().await
        });
    }

    // ------------------------------------------------------------ Templates

    fn list_templates(&self, done: Done<Vec<Template>>) {
        self.ask(fallback::LIST_TEMPLATES, done, |kisa| async move {
            kisa.running().templates.list().await
        });
    }

    fn save_template(&self, input: TemplateInput, done: Done<Template>) {
        self.ask(fallback::SAVE_TEMPLATE, done, |kisa| async move {
            kisa.running().templates.save(input).await
        });
    }

    fn delete_template(&self, template_id: TemplateId, done: Done<()>) {
        self.ask(fallback::DELETE_TEMPLATE, done, |kisa| async move {
            kisa.running().templates.delete(template_id).await
        });
    }

    // ------------------------------------------------------------ AI

    fn list_ai_providers(&self, done: Done<Vec<AiProviderStatus>>) {
        self.ask(fallback::LIST_AI_PROVIDERS, done, |kisa| async move {
            kisa.running().ai.list_providers().await
        });
    }

    fn ai_settings(&self, done: Done<AiSettings>) {
        self.ask(fallback::AI_SETTINGS, done, |kisa| async move {
            load_ai_settings(&kisa.running().db).await
        });
    }

    fn update_ai_settings(&self, settings: AiSettings, done: Done<AiSettings>) {
        self.ask(fallback::UPDATE_AI_SETTINGS, done, |kisa| async move {
            save_ai_settings(&kisa.running().db, settings).await
        });
    }

    fn generate_email_reply(&self, request: AiReplyRequest, done: Done<AiWrittenReply>) {
        self.ask(fallback::GENERATE_EMAIL_REPLY, done, |kisa| async move {
            kisa.running().ai.generate_reply(request).await
        });
    }

    fn generate_email(&self, request: AiEmailRequest, done: Done<AiWrittenDraft>) {
        self.ask(fallback::GENERATE_EMAIL, done, |kisa| async move {
            kisa.running().ai.generate_email(request).await
        });
    }

    fn cleanup_email_draft(&self, request: AiCleanupRequest, done: Done<AiWrittenDraft>) {
        self.ask(fallback::CLEANUP_EMAIL_DRAFT, done, |kisa| async move {
            kisa.running().ai.clean_up_draft(request).await
        });
    }

    fn ask_mailbox(&self, question: AiQuestion, done: Done<AiAnswer>) {
        self.ask(fallback::ASK_MAILBOX, done, |kisa| async move {
            let (id, events) = (question.id, Arc::clone(&kisa.0.events));
            let progress = move |step| events.send(KisaEvent::AiQuestionProgress { id, step });
            kisa.running().ai.answer_question(question, progress).await
        });
    }

    fn stop_question(&self, id: AiQuestionId, done: Done<()>) {
        self.ask(fallback::ASK_MAILBOX, done, move |kisa| async move {
            kisa.running().ai.stop_question(id);
            Ok(())
        });
    }

    fn list_writing_styles(&self, done: Done<Vec<WritingStyle>>) {
        self.ask(fallback::LIST_WRITING_STYLES, done, |kisa| async move {
            kisa.running().writing_styles.list().await
        });
    }

    fn save_writing_style(&self, input: WritingStyleInput, done: Done<WritingStyle>) {
        self.ask(fallback::SAVE_WRITING_STYLE, done, |kisa| async move {
            kisa.running().writing_styles.save(input).await
        });
    }

    fn delete_writing_style(&self, style_id: WritingStyleId, done: Done<()>) {
        self.ask(fallback::DELETE_WRITING_STYLE, done, |kisa| async move {
            kisa.running().writing_styles.delete(style_id).await
        });
    }

    fn count_sent_mail(&self, done: Done<Vec<SentMailCount>>) {
        self.ask(fallback::COUNT_SENT_MAIL, done, |kisa| async move {
            let counts = count_sent_messages(&kisa.running().db, MAX_STYLE_EMAILS)
                .await
                .map_err(|error| error.what)?;
            Ok(counts
                .into_iter()
                .map(|(account_id, count)| SentMailCount { account_id, count })
                .collect())
        });
    }

    fn learn_writing_styles(&self, request: LearnStylesRequest, done: Done<Vec<WritingStyle>>) {
        self.ask(fallback::LEARN_STYLES, done, |kisa| async move {
            let running = kisa.running();
            let accounts = request.account_ids.clone();
            let save = |learned: Vec<StyleLearned>, stop: CancellationToken| {
                let learned = learned.into_iter().map(|style| LearnedStyle {
                    target: match style.style {
                        Some(id) => StyleTarget::Rewrite(id),
                        None => StyleTarget::Add { name: style.name },
                    },
                    instructions: style.instructions,
                    examples: style.examples,
                });
                let is_stopped = move || stop.is_cancelled();
                running
                    .writing_styles
                    .save_learned(learned.collect(), accounts, is_stopped)
            };
            running.ai.learn_styles(request, save).await
        });
    }

    fn stop_learning_styles(&self, id: StyleLessonId, done: Done<()>) {
        self.ask(fallback::LEARN_STYLES, done, move |kisa| async move {
            kisa.running().ai.stop_learning_styles(id);
            Ok(())
        });
    }

    fn categorize_thread(&self, key: ThreadKey, done: Done<Vec<LabelId>>) {
        self.ask(fallback::CATEGORIZE_THREAD, done, |kisa| async move {
            kisa.running().ai.categorize_thread(key).await
        });
    }

    fn summarize_thread(&self, key: ThreadKey, done: Done<AiThreadSummary>) {
        self.ask(fallback::SUMMARIZE_THREAD, done, |kisa| async move {
            kisa.running().ai.summarize_thread(key).await
        });
    }

    // ------------------------------------------------------------ Updates

    fn update_status(&self, done: DoneBare<UpdateStatus>) {
        let updates = Arc::clone(&self.0.updates);
        self.0.runtime.spawn(async move { done(updates.status()) });
    }

    fn check_for_updates(&self, done: Done<UpdateStatus>) {
        let updates = Arc::clone(&self.0.updates);
        self.0.runtime.spawn(async move {
            let checked = updates.check().await;
            done(checked.map_err(|_| fallback::CHECK_FOR_UPDATES.into()));
        });
    }

    fn download_update(&self, done: Done<UpdateStatus>) {
        let updates = Arc::clone(&self.0.updates);
        self.0.runtime.spawn(async move {
            let fetched = updates.download().await;
            done(fetched.map_err(|_| fallback::DOWNLOAD_UPDATE.into()));
        });
    }

    fn install_update(&self, done: Done<()>) {
        let updates = Arc::clone(&self.0.updates);
        self.0.runtime.spawn(async move {
            let begun = updates.install().await;
            done(begun.map_err(|_| fallback::INSTALL_UPDATE.into()));
        });
    }
}

/// Reads files, which must not hold up the tasks that serve the UI.
async fn off_thread<T: Send + 'static>(
    failed: &'static str,
    work: impl FnOnce() -> Reply<T> + Send + 'static,
) -> Reply<T> {
    spawn_blocking(work)
        .await
        .unwrap_or_else(|_| Err(failed.into()))
}
