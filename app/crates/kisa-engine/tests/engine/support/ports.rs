//! Stand-ins for the parts of the app the engine asks things of.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use kisa_contracts::{
    AccountId, AccountSetupService, AppTheme, AttachmentPreviewService, ConfirmDialog, Done,
    EventSink, KisaEvent, NativeProgress, OpenFileDialog, SaveFileDialog, SenderBrand, ShellPort,
    ThreadId, ThreadKey, ThreadListChange, UserFile,
};
use kisa_demo::placeholder_password;
use kisa_engine::Engine;
use kisa_engine::ports::{BrandQuery, Categorizer, Notifier, SenderBrands, SignIns};
use kisa_mail::session::ImapAuth;
use kisa_mail::store::MailAccount;
use kisa_mail::{Fut, MailError};
use kisa_store::reads::NotificationMessage;
use tokio::sync::watch;
use zeroize::Zeroizing;

/// The events the UI got, in order.
pub struct Recorder {
    count: watch::Sender<usize>,
    events: Mutex<Vec<KisaEvent>>,
}

impl Default for Recorder {
    fn default() -> Self {
        Self {
            count: watch::Sender::new(0),
            events: Mutex::default(),
        }
    }
}

impl EventSink for Recorder {
    fn send(&self, event: KisaEvent) {
        self.events.lock().expect("no panic").push(event);
        self.count.send_modify(|count| *count += 1);
    }
}

impl Recorder {
    pub fn all(&self) -> Vec<KisaEvent> {
        self.events.lock().expect("no panic").clone()
    }

    pub fn count(&self) -> usize {
        *self.count.borrow()
    }

    /// The event at this place, once there is one.
    pub async fn at(&self, index: usize) -> KisaEvent {
        self.count
            .subscribe()
            .wait_for(|count| *count > index)
            .await
            .expect("the recorder lives");

        self.events.lock().expect("no panic")[index].clone()
    }

    /// The first event after the first `since` that this picks.
    pub async fn wait_for(&self, since: usize, is_it: impl Fn(&KisaEvent) -> bool) -> KisaEvent {
        for index in since.. {
            let event = self.at(index).await;

            if is_it(&event) {
                return event;
            }
        }

        unreachable!("a test sends fewer events than there are numbers")
    }
}

pub struct FakeSignIns;

impl SignIns for FakeSignIns {
    fn resolve<'a>(&'a self, account: &'a MailAccount) -> Fut<'a, Result<ImapAuth, MailError>> {
        Box::pin(async move {
            Ok(ImapAuth::Password {
                user: account.username.clone(),
                password: placeholder_password(),
            })
        })
    }

    fn refused<'a>(&'a self, _: &'a AccountId, _: &'a ImapAuth) -> Fut<'a, ()> {
        Box::pin(async {})
    }
}

/// Records what the user was told of new mail.
#[derive(Default)]
pub struct FakeNotifier {
    shown: Mutex<Vec<NotificationMessage>>,
}

impl FakeNotifier {
    pub fn shown(&self) -> Vec<NotificationMessage> {
        self.shown.lock().expect("no panic").clone()
    }

    pub fn shown_ids(&self) -> Vec<String> {
        self.shown()
            .into_iter()
            .map(|message| message.message_id.into())
            .collect()
    }
}

impl Notifier for FakeNotifier {
    fn is_supported(&self) -> bool {
        true
    }

    fn show<'a>(&'a self, _: &'a Engine, messages: Vec<NotificationMessage>) -> Fut<'a, ()> {
        self.shown.lock().expect("no panic").extend(messages);

        Box::pin(async {})
    }

    fn lists_changed(&self, _: &[ThreadListChange]) {}
}

/// Records whose servers it was allowed to contact.
#[derive(Default)]
pub struct FakeBrands {
    pub asked: Mutex<Vec<(String, bool)>>,
}

impl SenderBrands for FakeBrands {
    fn find<'a>(&'a self, sender: BrandQuery<'a>) -> Fut<'a, Option<SenderBrand>> {
        self.asked
            .lock()
            .expect("no panic")
            .push((sender.from_address.to_owned(), sender.allow_discovery));

        Box::pin(async { None })
    }
}

#[derive(Default)]
pub struct FakeCategorizer {
    pub asked: Mutex<Vec<(AccountId, Vec<ThreadId>)>>,
}

impl Categorizer for FakeCategorizer {
    fn is_enabled<'a>(&'a self, _: &'a AccountId) -> Fut<'a, bool> {
        Box::pin(async { true })
    }

    fn new_threads(&self, account_id: &AccountId, thread_ids: Vec<ThreadId>) {
        self.asked
            .lock()
            .expect("no panic")
            .push((account_id.clone(), thread_ids));
    }
}

/// A desktop with a badge and a clipboard.
#[derive(Default)]
pub struct FakeShell {
    badge: AtomicU32,
    copied: Mutex<Vec<String>>,
    pub refuses_copies: AtomicBool,
}

impl FakeShell {
    pub fn badge(&self) -> u32 {
        self.badge.load(Ordering::SeqCst)
    }

    pub fn copied(&self) -> Vec<String> {
        self.copied.lock().expect("no panic").clone()
    }
}

const NOT_ASKED: &str = "the engine asks the desktop for a badge and the clipboard only";

impl ShellPort for FakeShell {
    fn set_unread_badge(&self, count: u32) {
        self.badge.store(count, Ordering::SeqCst);
    }

    fn copy_text(&self, text: Zeroizing<String>, done: Done<()>) {
        if self.refuses_copies.load(Ordering::SeqCst) {
            return done(Err("private clipboard error".into()));
        }

        self.copied.lock().expect("no panic").push(text.to_string());
        done(Ok(()));
    }

    fn open_thread_window(&self, _: ThreadKey, _: Done<()>) {
        unreachable!("{NOT_ASKED}")
    }

    fn open_attachment_preview(
        &self,
        _: String,
        _: Arc<dyn AttachmentPreviewService>,
        _: Done<()>,
    ) {
        unreachable!("{NOT_ASKED}")
    }

    fn open_account_setup(&self, _: Arc<dyn AccountSetupService>, _: Done<()>) {
        unreachable!("{NOT_ASKED}")
    }

    fn focus_account_setup(&self) {
        unreachable!("{NOT_ASKED}")
    }

    fn close_account_setup(&self) {
        unreachable!("{NOT_ASKED}")
    }

    fn focus_main_window(&self) {
        unreachable!("{NOT_ASKED}")
    }

    fn is_main_window_visible(&self) -> bool {
        unreachable!("{NOT_ASKED}")
    }

    fn set_index_progress(&self, _: NativeProgress) {
        unreachable!("{NOT_ASKED}")
    }

    fn set_tray(&self, _: bool) {
        unreachable!("{NOT_ASKED}")
    }

    fn set_theme(&self, _: AppTheme) {
        unreachable!("{NOT_ASKED}")
    }

    fn open_external(&self, _: &str) -> bool {
        unreachable!("{NOT_ASKED}")
    }

    fn choose_save_path(&self, _: SaveFileDialog, _: Done<Option<PathBuf>>) {
        unreachable!("{NOT_ASKED}")
    }

    fn choose_file(&self, _: OpenFileDialog, _: Done<Option<UserFile>>) {
        unreachable!("{NOT_ASKED}")
    }

    fn confirm(&self, _: ConfirmDialog, _: Done<bool>) {
        unreachable!("{NOT_ASKED}")
    }

    fn show_startup_notice(&self, _: &str, _: &str) {
        unreachable!("{NOT_ASKED}")
    }

    fn relaunch(&self) {
        unreachable!("{NOT_ASKED}")
    }

    fn quit(&self) {
        unreachable!("{NOT_ASKED}")
    }
}
