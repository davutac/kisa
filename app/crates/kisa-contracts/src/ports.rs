//! What the services need from the desktop and the operating system, replaceable in tests.

use std::path::PathBuf;
use std::sync::Arc;

use zeroize::Zeroizing;

use crate::app::AppTheme;
use crate::ids::{AccountId, WindowId};
use crate::mail::{ThreadKey, UserFile};
use crate::reply::Done;
use crate::scheduled::{OutcomeKind, ScheduledKey};
use crate::service::{AccountSetupService, AttachmentPreviewService};

/// The windows, dialogs, tray and badge. Methods may be called from any thread and never block;
/// the implementation moves the work to the UI thread.
pub trait ShellPort: Send + Sync {
    /// Opens the conversation's window, or restores, shows and focuses the one it has.
    fn open_thread_window(&self, key: ThreadKey, done: Done<()>);

    /// Opens an attachment preview window and gives it this service, its only capability.
    fn open_attachment_preview(
        &self,
        title: String,
        preview: Arc<dyn AttachmentPreviewService>,
        done: Done<()>,
    );

    /// Shows the Add account surface and gives it this service, its only capability. One is open
    /// at a time: another call replaces it, calling `close` on the service it had.
    fn open_account_setup(&self, setup: Arc<dyn AccountSetupService>, done: Done<()>);
    fn focus_account_setup(&self);
    /// Takes the surface down after a successful sign-in. Does not call `close` on its service.
    fn close_account_setup(&self);

    /// Restores, shows and focuses the main window, creating it if there is none.
    fn focus_main_window(&self);
    /// Whether it exists, is shown and is not minimized.
    fn is_main_window_visible(&self) -> bool;

    /// 0 removes the badge.
    fn set_unread_badge(&self, count: u32);
    fn set_index_progress(&self, progress: NativeProgress);
    /// Shows or removes the tray icon.
    fn set_tray(&self, visible: bool);
    /// Applies the theme to windows, menus and message content.
    fn set_theme(&self, theme: AppTheme);

    /// Puts text on the clipboard. It may be a one-time code, so it is wiped after use and must
    /// not be logged.
    fn copy_text(&self, text: Zeroizing<String>, done: Done<()>);

    /// Opens an address in the browser. Only `http` and `https`; false when refused.
    fn open_external(&self, url: &str) -> bool;

    /// Asks where to save a file, confirming before one is replaced. `None` when cancelled.
    fn choose_save_path(&self, dialog: SaveFileDialog, done: Done<Option<PathBuf>>);
    /// Asks for one existing file. `None` when cancelled.
    fn choose_file(&self, dialog: OpenFileDialog, done: Done<Option<UserFile>>);
    /// Asks a question with two answers; true for the first. The asker checks that the question
    /// still stands, since the answer can come much later.
    fn confirm(&self, dialog: ConfirmDialog, done: Done<bool>);

    /// A warning with one OK button over the main window.
    fn show_startup_notice(&self, message: &str, detail: &str);

    /// Both quit through the normal closing steps.
    fn relaunch(&self);
    fn quit(&self);
}

/// Index progress as the Dock or taskbar shows it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NativeProgress {
    Hidden,
    Indeterminate,
    /// 0 to 1.
    Ratio(f64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileFilter {
    pub name: String,
    /// Without the dot.
    pub extensions: Vec<String>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct SaveFileDialog {
    pub title: String,
    pub default_name: String,
    pub filters: Vec<FileFilter>,
    /// The window the dialog belongs to, when a window asked for it.
    pub parent: Option<WindowId>,
}

redacted_debug!(SaveFileDialog {
    title,
    filters,
    parent
});

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenFileDialog {
    pub title: String,
    pub filters: Vec<FileFilter>,
    pub parent: Option<WindowId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfirmDialog {
    pub title: String,
    pub message: String,
    pub detail: String,
    pub accept: String,
    pub refuse: String,
    /// Which button Return presses. Escape always refuses.
    pub accept_is_default: bool,
    /// Drawn as a warning rather than information.
    pub warning: bool,
}

/// The operating system's notifications.
pub trait NotificationPort: Send + Sync {
    /// Whether the system can show any.
    fn is_supported(&self) -> bool;
    /// Hands a notification to the system. False when it cannot show any, so that the caller does
    /// not count the user as told.
    fn show(&self, notification: OsNotification) -> bool;
    /// Takes notifications down. Unknown and already dismissed ids are ignored.
    fn close(&self, ids: &[String]);
}

/// Hears what the user did with a notification. A click can arrive after a restart, for an
/// account that is gone.
pub trait NotificationListener: Send + Sync {
    fn activated(&self, activation: NotificationActivation);
}

/// A notification, already cleaned and shortened. It never contains a one-time code.
#[derive(Clone, PartialEq, Eq)]
pub struct OsNotification {
    pub id: String,
    /// Groups an account's notifications.
    pub group: Option<AccountId>,
    pub title: String,
    pub subtitle: Option<String>,
    pub body: String,
    /// A PNG.
    pub icon: Option<Arc<[u8]>>,
    /// Buttons beside the click itself.
    pub buttons: Vec<NotificationChoice>,
    pub silent: bool,
    pub target: Option<NotificationTarget>,
}

redacted_debug!(OsNotification {
    id,
    group,
    buttons,
    silent,
    target
});

/// What a notification is about. All that travels with it, since the system keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotificationTarget {
    Thread(ThreadKey),
    /// Clicking copies the thread's latest code, then marks it read.
    OneTimeCode(ThreadKey),
    Scheduled {
        key: ScheduledKey,
        kind: OutcomeKind,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NotificationChoice {
    /// The notification itself rather than one of its buttons.
    Click,
    Open,
    MarkAsRead,
    Trash,
}

impl NotificationChoice {
    /// The button's label; empty for the click, which has none.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Click => "",
            Self::Open => "Open",
            Self::MarkAsRead => "Mark as read",
            Self::Trash => "Trash",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationActivation {
    pub id: String,
    pub choice: NotificationChoice,
    pub target: Option<NotificationTarget>,
}

/// Seals secrets for storage on disk. Calls block and may show a system prompt: never on the UI
/// thread.
pub trait Sealer: Send + Sync {
    fn seal(&self, context: SealContext<'_>, plaintext: &[u8]) -> Result<Vec<u8>, SealError>;
    fn open(
        &self,
        context: SealContext<'_>,
        sealed: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, SealError>;
}

/// What a sealed blob belongs to. It is authenticated with the blob, so one copied to another
/// account's row does not open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SealContext<'a> {
    DatabaseKey,
    Account(&'a AccountId),
}

/// Never quotes its input.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SealError {
    /// The system's credential store could not be used now. Worth trying again; not a reason to
    /// ask for a new sign-in or to replace a key.
    #[error("secure credential storage is unavailable")]
    Unavailable,
    /// The blob is damaged, was sealed by another key or belongs to something else.
    #[error("the sealed data cannot be opened")]
    Unreadable,
}
