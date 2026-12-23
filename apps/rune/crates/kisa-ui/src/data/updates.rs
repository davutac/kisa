//! The state of app updates, and what the buttons about them do.

use crate::ui::Ui;
use crate::windows::{MAIN, WindowId};
use kisa_contracts::{UpdateStatus, UserError};
use kisa_kit::ui::confirm::Question;
use kisa_kit::ui::toast::{Toast, ToastKind};
use rune::Tx;

pub struct Updates {
    status: UpdateStatus,
    /// A check the user asked for is under way.
    is_checking: bool,
    has_event: bool,
}

impl Default for Updates {
    fn default() -> Self {
        Self {
            status: UpdateStatus::Unsupported,
            is_checking: false,
            has_event: false,
        }
    }
}

impl Updates {
    pub fn status(&self) -> &UpdateStatus {
        &self.status
    }

    pub fn is_checking(&self) -> bool {
        self.is_checking || self.status == UpdateStatus::Checking
    }
}

pub(super) fn load(ui: &Ui) {
    ui.ask_bare(
        MAIN,
        |service, done| service.update_status(done),
        |ui, status, _| {
            if !ui.data.updates.has_event {
                ui.data.updates.status = status;
            }
        },
    );
}

pub(crate) fn changed(ui: &mut Ui, status: UpdateStatus) {
    ui.data.updates.has_event = true;
    ui.data.updates.status = status;
}

/// Looks for an update and says how that went, either way.
pub fn check(ui: &mut Ui, win: WindowId) {
    ui.data.updates.is_checking = true;
    ui.ask(
        win,
        |service, done| service.check_for_updates(done),
        move |ui, reply, tx| {
            ui.data.updates.is_checking = false;
            let status = match reply {
                Ok(status) => status,
                Err(error) => return failed(ui, win, &error, "Please try again later.", tx),
            };
            let found = |title: &str, description: String, kind| {
                Some(Toast::new(kind, title).description(description))
            };
            let toast = match &status {
                UpdateStatus::Idle => found(
                    "You're up to date",
                    "No update is available right now.".to_owned(),
                    ToastKind::Success,
                ),
                UpdateStatus::Available { version } => found(
                    "Update found",
                    format!("Version {version} is available to download."),
                    ToastKind::Info,
                ),
                UpdateStatus::Downloading { version, .. } => found(
                    "Update found",
                    format!("Downloading version {version}."),
                    ToastKind::Info,
                ),
                UpdateStatus::Ready { version } => found(
                    "Update ready",
                    format!("Version {version} can be installed now."),
                    ToastKind::Success,
                ),
                UpdateStatus::Checking | UpdateStatus::Unsupported => None,
            };
            if let Some(toast) = toast {
                ui.toast(win, toast, tx);
            }
        },
    );
}

/// Its progress arrives as events.
pub fn download(ui: &Ui) {
    ui.ask(
        MAIN,
        |service, done| service.download_update(done),
        |ui, reply, tx| {
            if let Err(error) = reply {
                failed(ui, MAIN, &error, "Please try again.", tx);
            }
        },
    );
}

/// Asks first: Kisa closes to install.
pub fn install(ui: &mut Ui, win: WindowId, version: &str) {
    ui.window_mut(win).confirms.ask(
        Question::new("Install update now?")
            .description(format!(
                "Kisa will close and restart to install version {version}."
            ))
            .confirm_label("Install and Restart")
            .on_answer(move |ui: &mut Ui, yes, _| {
                if yes {
                    ui.ask(
                        win,
                        |service, done| service.install_update(done),
                        move |ui, reply, tx| {
                            if let Err(error) = reply {
                                failed(ui, win, &error, "Please try again.", tx);
                            }
                        },
                    );
                }
            }),
    );
}

fn failed(ui: &mut Ui, win: WindowId, error: &UserError, advice: &str, tx: &mut Tx) {
    let toast = Toast::new(ToastKind::Error, error.message()).description(advice);
    ui.toast(win, toast, tx);
}
