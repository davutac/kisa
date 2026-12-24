use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use kisa_contracts::{
    AccountSetupService, AppTheme, AttachmentPreviewService, ConfirmDialog, Done, NativeProgress,
    OpenFileDialog, SaveFileDialog, ShellPort, ThreadKey, UserFile, Zeroizing,
};
use tokio::sync::mpsc;

/// Records what the shell is asked, and hands a test each page meant for the browser.
pub struct FakeShell {
    pub calls: Mutex<Vec<&'static str>>,
    /// The service of each setup window opened, oldest first.
    pub windows: Mutex<Vec<Arc<dyn AccountSetupService>>>,
    pub refuses_browser: AtomicBool,
    pub refuses_window: AtomicBool,
    pages: mpsc::UnboundedSender<String>,
    opened: tokio::sync::Mutex<mpsc::UnboundedReceiver<String>>,
}

impl FakeShell {
    pub fn new() -> Self {
        let (pages, opened) = mpsc::unbounded_channel();

        Self {
            calls: Mutex::default(),
            windows: Mutex::default(),
            refuses_browser: AtomicBool::new(false),
            refuses_window: AtomicBool::new(false),
            pages,
            opened: tokio::sync::Mutex::new(opened),
        }
    }

    /// The next page the browser was asked to open.
    pub async fn next_page(&self) -> String {
        self.opened.lock().await.recv().await.unwrap()
    }

    pub fn pages_waiting(&self) -> usize {
        self.opened.try_lock().unwrap().len()
    }

    pub fn window(&self) -> Arc<dyn AccountSetupService> {
        Arc::clone(self.windows.lock().unwrap().last().unwrap())
    }

    pub fn take_calls(&self) -> Vec<&'static str> {
        std::mem::take(&mut self.calls.lock().unwrap())
    }

    fn call(&self, name: &'static str) {
        self.calls.lock().unwrap().push(name);
    }
}

impl ShellPort for FakeShell {
    fn open_external(&self, url: &str) -> bool {
        if self.refuses_browser.load(Ordering::SeqCst) {
            return false;
        }
        self.pages.send(url.to_owned()).is_ok()
    }

    fn open_account_setup(&self, setup: Arc<dyn AccountSetupService>, done: Done<()>) {
        self.call("open setup");
        // As the contract says: the service of the window it replaces is closed.
        let replaced = self.windows.lock().unwrap().last().cloned();
        if let Some(replaced) = replaced {
            replaced.close();
        }
        self.windows.lock().unwrap().push(setup);

        done(if self.refuses_window.load(Ordering::SeqCst) {
            Err("Could not open account setup".into())
        } else {
            Ok(())
        });
    }

    fn focus_account_setup(&self) {
        self.call("focus setup");
    }

    fn close_account_setup(&self) {
        self.call("close setup");
    }

    fn focus_main_window(&self) {
        self.call("focus main");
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
    fn choose_save_path(&self, _: SaveFileDialog, _: Done<Option<PathBuf>>) {
        unreachable!()
    }
    fn choose_file(&self, _: OpenFileDialog, _: Done<Option<UserFile>>) {
        unreachable!()
    }
    fn confirm(&self, _: ConfirmDialog, _: Done<bool>) {
        unreachable!()
    }
    fn show_startup_notice(&self, _: &str, _: &str) {
        unreachable!()
    }
    fn relaunch(&self) {
        unreachable!()
    }
    fn quit(&self) {
        unreachable!()
    }
}
