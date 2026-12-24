//! What the services ask of the desktop. They call from any thread; all of it happens on the UI
//! thread, a moment later.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use kisa_contracts::{
    AccountSetupService, AppTheme, AttachmentPreviewService, ConfirmDialog, Done, FileFilter,
    NativeProgress, OpenFileDialog, SaveFileDialog, ShellPort, ThreadKey, UserFile, WindowId,
};
use kisa_html::external_link;
use kisa_ui::ui::Ui;
use kisa_ui::windows::{self, MAIN};
use kisa_webview::appkit::dock::{DockProgress, set_dock_progress};
use rune::{AppHandle, ColorScheme, FileDialogOptions, MessageButton, MessageDialog, Tx};
use zeroize::Zeroizing;

use crate::running::running;
use crate::tray;

const NOT_COPIED: &str = "The clipboard could not be used.";
const NO_DIALOG: &str = "The file dialog could not be opened.";

pub struct Desktop {
    /// The main window, and through it the app.
    pub handle: AppHandle<Ui>,
}

impl Desktop {
    /// Runs something with the `Tx` of the window that asked, or of the main one.
    fn over(&self, parent: Option<WindowId>, then: impl FnOnce(&mut Ui, &mut Tx) + Send + 'static) {
        self.handle.update(move |ui, tx| {
            let win = parent
                .filter(|win| ui.window(*win).is_some())
                .unwrap_or(MAIN);
            ui.in_window(win, tx, then);
        });
    }
}

impl ShellPort for Desktop {
    fn open_thread_window(&self, key: ThreadKey, done: Done<()>) {
        self.handle.update(move |ui, tx| {
            windows::open_conversation(ui, key, tx);
            done(Ok(()));
        });
    }

    fn open_attachment_preview(
        &self,
        title: String,
        preview: Arc<dyn AttachmentPreviewService>,
        done: Done<()>,
    ) {
        self.handle.update(move |ui, tx| {
            windows::open_preview(ui, &title, preview, tx);
            done(Ok(()));
        });
    }

    fn open_account_setup(&self, setup: Arc<dyn AccountSetupService>, done: Done<()>) {
        self.handle.update(move |ui, tx| {
            windows::open_account_setup(ui, setup, tx);
            done(Ok(()));
        });
    }

    fn focus_account_setup(&self) {
        self.handle
            .update(|ui, tx| windows::focus_account_setup(ui, tx));
    }

    fn close_account_setup(&self) {
        self.handle.update(windows::close_account_setup);
    }

    fn focus_main_window(&self) {
        running().show_main();
    }

    fn is_main_window_visible(&self) -> bool {
        self.handle.is_visible() && self.handle.is_minimized() != Some(true)
    }

    fn set_unread_badge(&self, count: u32) {
        self.handle.update_if(move |_, _| {
            let badge = (count > 0).then_some(count);
            if let Err(error) = rune::taskbar::set_app_badge(badge) {
                tracing::debug!(?error, "the unread badge is not shown");
            }
            tray::set_unread(count);
            false
        });
    }

    fn set_index_progress(&self, progress: NativeProgress) {
        #[expect(clippy::cast_possible_truncation, reason = "a share from 0 to 1")]
        let progress = match progress {
            NativeProgress::Hidden => DockProgress::Hidden,
            NativeProgress::Indeterminate => DockProgress::Indeterminate,
            NativeProgress::Ratio(share) => DockProgress::Fraction(share as f32),
        };
        self.handle.update_if(move |_, _| {
            set_dock_progress(progress);
            false
        });
    }

    fn set_tray(&self, visible: bool) {
        self.handle.update_if(move |_, _| {
            tray::show(visible);
            false
        });
    }

    fn set_theme(&self, theme: AppTheme) {
        self.handle.set_color_scheme(match theme {
            AppTheme::Dark => ColorScheme::Dark,
            AppTheme::Light => ColorScheme::Light,
            AppTheme::System => ColorScheme::System,
        });
    }

    fn copy_text(&self, text: Zeroizing<String>, done: Done<()>) {
        self.handle.update(move |_, tx| {
            tx.copy_then(text.as_str(), move |_: &mut Ui, result, _| {
                done(result.map_err(|_| NOT_COPIED.into()));
            });
        });
    }

    fn open_external(&self, url: &str) -> bool {
        let Some(url) = external_link(url).map(str::to_owned) else {
            return false;
        };
        self.handle.update_if(move |_, tx| {
            // The address is private, and so is why it did not open.
            if tx.open_url_redacted(&url).is_err() {
                tracing::warn!("a link did not open");
            }
            false
        });

        true
    }

    fn choose_save_path(&self, dialog: SaveFileDialog, done: Done<Option<PathBuf>>) {
        let options = FileDialogOptions {
            title: dialog.title,
            file_name: Some(dialog.default_name),
            filters: filters(dialog.filters),
            ..FileDialogOptions::default()
        };
        self.over(dialog.parent, move |_, tx| {
            tx.save_file(options, move |_: &mut Ui, chosen, _| {
                done(chosen.map_err(|_| NO_DIALOG.into()));
            });
        });
    }

    fn choose_file(&self, dialog: OpenFileDialog, done: Done<Option<UserFile>>) {
        let options = FileDialogOptions {
            title: dialog.title,
            filters: filters(dialog.filters),
            ..FileDialogOptions::default()
        };
        self.over(dialog.parent, move |_, tx| {
            tx.open_file(options, move |_: &mut Ui, chosen, _| {
                done(match chosen {
                    Ok(None) => Ok(None),
                    Ok(Some(path)) => picked(&path).map(Some).ok_or_else(|| NO_DIALOG.into()),
                    Err(_) => Err(NO_DIALOG.into()),
                });
            });
        });
    }

    fn confirm(&self, dialog: ConfirmDialog, done: Done<bool>) {
        self.handle.update(move |_, _| {
            let question = if dialog.warning {
                MessageDialog::warning(dialog.message)
            } else {
                MessageDialog::info(dialog.message)
            };
            let (accept, refuse) = if dialog.accept_is_default {
                (
                    MessageButton::default_action(dialog.accept),
                    MessageButton::cancel(dialog.refuse),
                )
            } else {
                (
                    MessageButton::new(dialog.accept),
                    MessageButton::default_action(dialog.refuse),
                )
            };
            let chosen = question
                .title(dialog.title)
                .detail(dialog.detail)
                .button(accept)
                .button(refuse)
                .show();
            done(Ok(chosen == Some(0)));
        });
    }

    fn show_startup_notice(&self, message: &str, detail: &str) {
        let notice = MessageDialog::warning(message)
            .title("Kisa")
            .detail(detail)
            .button(MessageButton::default_action("OK"));
        self.handle.update_if(move |_, _| {
            notice.show();
            false
        });
    }

    fn relaunch(&self) {
        self.handle.request_relaunch();
    }

    fn quit(&self) {
        self.handle.request_quit();
    }
}

fn filters(filters: Vec<FileFilter>) -> Vec<(String, Vec<String>)> {
    filters
        .into_iter()
        .map(|filter| (filter.name, filter.extensions))
        .collect()
}

fn picked(path: &Path) -> Option<UserFile> {
    UserFile::from_a_file_the_user_picked_dropped_or_pasted(path.to_owned(), "").ok()
}
