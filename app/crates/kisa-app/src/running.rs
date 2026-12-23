//! The app as it runs. Rune's hooks are plain functions and find it here.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use kisa_demo::DemoProfile;
use kisa_electron::SharedMailbox;
use kisa_services::Kisa;
use kisa_settings::{AppSettingsFile, FileWriter};
use kisa_ui::nav::{self, Shortcut};
use kisa_ui::ui::Ui;
use rune::{QuitCleanup, QuitReason, Tx};
use tokio::runtime::Runtime;

use crate::desktop::Desktop;

/// What the system gives an app when the user signs out or shuts down.
const LAST_MOMENTS: Duration = Duration::from_secs(2);

static RUNNING: OnceLock<Running> = OnceLock::new();

pub struct Running {
    pub app_settings: Arc<AppSettingsFile>,
    pub demo: Mutex<Option<DemoProfile>>,
    pub desktop: Arc<Desktop>,
    pub is_online: Arc<AtomicBool>,
    pub kisa: Kisa,
    /// The user was asked about unsaved work, or there was none.
    pub may_quit: AtomicBool,
    pub runtime: Runtime,
    pub shared_mailbox: Option<Arc<SharedMailbox>>,
    pub writer: FileWriter,
}

/// Comes forward, if the app runs already.
pub fn show_main() {
    if let Some(running) = RUNNING.get() {
        running.show_main();
    }
}

/// Call it only once the app runs.
pub fn running() -> &'static Running {
    RUNNING.get().expect("the app runs")
}

impl Running {
    /// Once, before the app runs.
    pub fn begin(self) -> &'static Self {
        assert!(RUNNING.set(self).is_ok(), "the app runs once");

        running()
    }

    /// Restores, shows and focuses the main window.
    pub fn show_main(&self) {
        self.desktop.handle.set_dock_icon(true);
        self.desktop.handle.open();
    }

    /// Brings the main window forward at what a shortcut outside it leads to.
    pub fn show_main_at(&self, shortcut: Shortcut) {
        self.show_main();
        self.desktop
            .handle
            .update(move |ui, tx| nav::come_to(ui, shortcut, tx));
    }

    /// Keeps Kisa running out of sight. `is_last` says that no other window is open.
    pub fn hide_main(&self, is_last: bool) {
        self.desktop.handle.hide();

        if is_last {
            self.desktop.handle.set_dock_icon(false);
        }
    }

    pub fn runs_in_background(&self) -> bool {
        self.app_settings.current().run_in_background
    }

    /// A window beside the main one opened or closed. The Dock shows Kisa while it has a window,
    /// and without one Kisa quits, unless it is to run in the background.
    pub fn beside_changed(&self, any_open: bool) {
        let handle = &self.desktop.handle;

        if any_open {
            handle.set_dock_icon(true);
        } else if !handle.is_visible() {
            if self.runs_in_background() {
                handle.set_dock_icon(false);
            } else {
                handle.request_quit();
            }
        }
    }

    /// Asks about unsaved work, and quits unless the user wants to stay. True when nothing had to be
    /// asked.
    pub fn ask_to_quit(&'static self, ui: &mut Ui, tx: &mut Tx) -> bool {
        if self.may_quit.load(Ordering::SeqCst) {
            return true;
        }

        let was_asked = Arc::new(AtomicBool::new(false));
        let asked = Arc::clone(&was_asked);
        kisa_ui::root::prepare_to_quit(ui, tx, move |_, may_quit, tx| {
            self.may_quit.store(may_quit, Ordering::SeqCst);

            if asked.load(Ordering::SeqCst) {
                if may_quit {
                    tx.request_quit();
                } else {
                    tx.cancel_quit();
                }
            }
        });

        let may_quit = self.may_quit.load(Ordering::SeqCst);
        was_asked.store(true, Ordering::SeqCst);

        if !may_quit {
            // The question is in the main window.
            self.show_main();
        }

        may_quit
    }

    /// Quits for an update: asks about unsaved work, hands over to the new version, and closes as
    /// ever. That version waits until this process is gone, and with it the hold on the mailbox.
    pub fn leave_to_update(&'static self, hand_over: Box<dyn FnOnce() -> bool + Send>) {
        self.desktop
            .handle
            .request_quit_then(QuitReason::Update, move |may_quit| {
                if !may_quit {
                    return;
                }

                if hand_over() {
                    self.desktop.handle.quit();
                } else {
                    self.may_quit.store(false, Ordering::SeqCst);
                    self.desktop.handle.cancel_quit();
                }
            });
    }

    /// Finishes what must not be cut off, off the UI thread.
    pub fn finish(&'static self, cleanup: QuitCleanup) {
        self.kisa.begin_quit();
        self.runtime.spawn(async move {
            self.kisa.shut_down().await;
            let _ = tokio::task::spawn_blocking(|| self.let_go()).await;
            cleanup.finish();
        });
    }

    /// The system is ending the session and waits for no one.
    pub fn finish_at_once(&self) {
        let _ = self
            .runtime
            .block_on(async { tokio::time::timeout(LAST_MOMENTS, self.kisa.shut_down()).await });
        self.let_go();
    }

    /// Writes the last preferences. Now that nothing is open any more, the Electron app may have the
    /// shared mailbox, and demo mode's folder goes.
    fn let_go(&self) {
        self.writer.flush();

        if let Some(shared) = &self.shared_mailbox {
            shared.close();
        }

        let demo = self
            .demo
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();

        if let Some(demo) = demo {
            demo.remove();
        }
    }
}
