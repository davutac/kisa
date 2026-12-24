//! Data: bringing in another database, the recovery key, and how long images are kept.

pub(super) mod import;

use super::rows::{BUTTON_SIDE, build, busy_icon, quiet};
use super::target::Setting;
use super::{is_on_page, state};
use crate::data::app_settings;
use crate::ui::Ui;
use crate::windows::MAIN;
use import::Import;
use kisa_contracts::{
    ImportProgress, ImportState, ImportStatus, InlineImageRetention, RestartKind, SaveOutcome,
};
use kisa_kit::Look;
use kisa_kit::icons::lucide::{DOWNLOAD, ROTATE_CW, TRASH_2, UPLOAD};
use kisa_kit::ui::button::{Button, Variant};
use kisa_kit::ui::confirm::Question;
use kisa_kit::ui::menu::{Menu, MenuItem, MenuState, value_button};
use kisa_kit::ui::settings::{SettingsRow, settings_page, settings_rows, settings_section};
use kisa_kit::ui::toast::{Toast, ToastKind};
use rune::{Align, El};

#[derive(Default)]
pub(super) struct State {
    /// Whether an import waits for a restart is the engine's to say. This is its last answer, asked
    /// for again after everything here that can change it.
    status: Option<ImportStatus>,
    progress: Option<ImportProgress>,
    import: Option<Import>,
    /// Counts the times the overlay opened.
    attempt: u64,
    is_exporting: bool,
    pending: Option<Pending>,
    images: MenuState,
}

/// What is being done with the import that waits.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pending {
    Discard,
    Restart,
}

impl State {
    pub fn is_importing(&self) -> bool {
        self.import.is_some()
    }
}

fn data(ui: &mut Ui) -> &mut State {
    &mut state(ui).view.data
}

pub(super) fn arrived(ui: &mut Ui) {
    refresh_status(ui);
}

pub(super) fn left(ui: &mut Ui) {
    import::abandon(ui);
}

pub(super) fn progressed(ui: &mut Ui, progress: ImportProgress) {
    if super::is_open(ui) && super::page(ui) == &super::Page::Data {
        data(ui).progress = Some(progress);
        refresh_status(ui);
    }
}

fn refresh_status(ui: &mut Ui) {
    let visit = state(ui).visit;
    ui.ask(
        MAIN,
        |service, done| service.database_import_status(done),
        move |ui, reply, _| {
            // After a failure the last answer stays; the next refresh asks again.
            if let Ok(status) = reply
                && is_on_page(ui, visit)
            {
                data(ui).status = Some(status);
            }
        },
    );
}

fn progress_label(progress: ImportProgress) -> &'static str {
    match progress {
        ImportProgress::Copying => "Copying the database into a safe staging area…",
        ImportProgress::Validating => "Checking the database and recovery key…",
        ImportProgress::Preparing => "Preparing the restart-safe handoff…",
        ImportProgress::Ready => "Ready—restart Kisa to activate the imported database.",
    }
}

// ---------------------------------------------------------------- What the buttons do

/// The key itself goes from the engine to the file the user chose. It never comes here.
fn export_key(ui: &mut Ui) {
    data(ui).is_exporting = true;
    let visit = state(ui).visit;
    ui.ask(
        MAIN,
        |service, done| service.export_database_recovery_key(done),
        move |ui, reply, tx| {
            if is_on_page(ui, visit) {
                data(ui).is_exporting = false;
            }
            match reply {
                Ok(SaveOutcome::Saved) => {
                    let title = "Database recovery key exported";
                    ui.toast(MAIN, Toast::new(ToastKind::Success, title), tx);
                }
                Ok(SaveOutcome::Cancelled) => {}
                Err(error) => ui.show_error(MAIN, error.message(), tx),
            }
        },
    );
}

fn ask_discard(ui: &mut Ui) {
    let question = Question::new("Discard the waiting import?")
        .description(
            "Kisa keeps using the current database. The file you imported from is not changed; \
             import it again to use it.",
        )
        .cancel_label("Keep import")
        .confirm_label("Discard import")
        .destructive()
        .on_answer(|ui: &mut Ui, yes, _| {
            if yes {
                discard(ui);
            }
        });
    ui.window_mut(MAIN).confirms.ask(question);
}

fn discard(ui: &mut Ui) {
    data(ui).pending = Some(Pending::Discard);
    let visit = state(ui).visit;
    ui.ask(
        MAIN,
        |service, done| service.discard_database_import(done),
        move |ui, reply, tx| {
            let is_here = is_on_page(ui, visit);
            if is_here {
                data(ui).pending = None;
            }
            match reply {
                Ok(()) => {
                    if is_here {
                        // The Import row must stop saying that a restart will activate it.
                        data(ui).progress = None;
                        refresh_status(ui);
                    }
                    let title = "Database import discarded";
                    ui.toast(MAIN, Toast::new(ToastKind::Success, title), tx);
                }
                Err(error) => ui.show_error(MAIN, error.message(), tx),
            }
        },
    );
}

fn restart(ui: &mut Ui) {
    data(ui).pending = Some(Pending::Restart);
    let visit = state(ui).visit;
    ui.ask(
        MAIN,
        |service, done| service.restart_for_database_import(done),
        move |ui, reply, tx| {
            if let Err(error) = reply {
                ui.show_error(MAIN, error.message(), tx);
            }
            if is_on_page(ui, visit) {
                data(ui).pending = None;
                refresh_status(ui);
            }
        },
    );
}

// ---------------------------------------------------------------- The page

pub(super) fn page(ui: &Ui, look: Look, layer: &mut Vec<El>) -> El {
    let state = &ui.main().settings.view.data;
    if let Some(import) = &state.import {
        import::overlay(look, import, state.progress, layer);
    }
    let import_state = state.status.as_ref().map(|status| status.state);
    let is_running = state.import.as_ref().is_some_and(Import::is_running);

    let mut rows = Vec::new();
    if let Some(status) = &state.status
        && status.state == ImportState::RestartPending
    {
        rows.push(waiting(look, status.restart, state.pending));
    }
    let import_text = state.progress.map_or(
        "Restore an existing Kisa database using its recovery key",
        progress_label,
    );
    rows.push(build(
        ui,
        look,
        Setting::ImportDatabase,
        SettingsRow::new(look, "Import database")
            .description(look, import_text)
            .action(
                Button::new("database-import")
                    .label("Import")
                    .name("Import database")
                    .description(import_text)
                    .variant(Variant::Secondary)
                    .icon(&UPLOAD)
                    .px(BUTTON_SIDE)
                    .disabled(
                        state.is_exporting
                            || is_running
                            || state.pending.is_some()
                            || import_state == Some(ImportState::Importing),
                    )
                    .on_press(quiet(import::open))
                    .build(look),
            ),
    ));
    let key_text = "Export the portable key needed to recover this encrypted database";
    let label = if state.is_exporting {
        "Exporting…"
    } else {
        "Export key"
    };
    rows.push(build(
        ui,
        look,
        Setting::RecoveryKey,
        SettingsRow::new(look, "Recovery key")
            .description(look, key_text)
            .action(
                busy_icon(
                    look,
                    Button::new("database-export-key")
                        .label(label)
                        .name("Recovery key")
                        .description(key_text)
                        .variant(Variant::Secondary),
                    &DOWNLOAD,
                    state.is_exporting,
                )
                .disabled(state.is_exporting || is_running)
                .on_press(quiet(export_key))
                .build(look),
            ),
    ));
    let images = images(ui, look, layer);
    settings_page([
        settings_section(look, "Database", None, settings_rows(look, rows)),
        settings_section(look, "Images", None, settings_rows(look, [images])),
    ])
}

/// Shown while an imported database waits for a restart. Until then every change still goes to the
/// current one, so the wait stays visible and has a way out other than restarting.
fn waiting(look: Look, restart_kind: RestartKind, pending: Option<Pending>) -> El {
    let (action, description) = match restart_kind {
        RestartKind::Quit => (
            "Quit now",
            "Kisa is still using the current database. Quit and start Kisa again to switch to the \
             imported one. Anything that changes before then stays with the current database, \
             which is kept as a backup.",
        ),
        RestartKind::Relaunch => (
            "Restart now",
            "Kisa is still using the current database. Restart to switch to the imported one. \
             Anything that changes before then stays with the current database, which is kept as a \
             backup.",
        ),
    };
    let button = |key: &str, label: &str, art, kind| {
        busy_icon(
            look,
            Button::new(key).label(label).description(description),
            art,
            pending == Some(kind),
        )
        .disabled(pending.is_some())
    };
    SettingsRow::new(look, "Imported database waiting")
        .description(look, description)
        .action(
            button(
                "database-discard",
                "Discard import",
                &TRASH_2,
                Pending::Discard,
            )
            .variant(Variant::Ghost)
            .on_press(quiet(ask_discard))
            .build(look),
        )
        .action(
            button("database-restart", action, &ROTATE_CW, Pending::Restart)
                .variant(Variant::Secondary)
                .on_press(quiet(restart))
                .build(look),
        )
        .build(look)
}

const RETENTION: [(InlineImageRetention, &str); 4] = [
    (InlineImageRetention::Days30, "30 days"),
    (InlineImageRetention::Days90, "90 days"),
    (InlineImageRetention::Days365, "1 year"),
    (InlineImageRetention::Forever, "Forever"),
];

fn images(ui: &Ui, look: Look, layer: &mut Vec<El>) -> El {
    let current = ui.data.app_settings.get().inline_image_retention;
    let label = RETENTION
        .into_iter()
        .find(|(retention, _)| *retention == current)
        .map_or("", |(_, label)| label);
    let description = "Images sent inside an email are saved when you open it, so it opens without \
                       downloading them again. Images from emails you have not opened for this \
                       long are removed.";
    let name = format!("Keep images from opened emails, {label}");
    let menu = Menu::new("settings-images")
        .align(Align::End)
        .entries(RETENTION.map(|(retention, label)| {
            MenuItem::radio(label, label, retention == current)
                .on_select(quiet(move |ui| {
                    app_settings::update(ui, |settings| {
                        settings.inline_image_retention = retention;
                    });
                }))
                .into()
        }))
        .build(
            look,
            value_button(look, name, label).description(description),
            &ui.main().settings.view.data.images,
            |ui: &mut Ui| &mut data(ui).images,
            layer,
        );
    build(
        ui,
        look,
        Setting::InlineImages,
        SettingsRow::new(look, "Keep images from opened emails")
            .description(look, description)
            .action(menu),
    )
}
