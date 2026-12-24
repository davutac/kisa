//! Importing a database: choosing the file and its recovery key, then waiting for the engine.
//!
//! The engine keeps both files. Here are only their names, for as long as the import is on screen:
//! no part of this may reach a log or outlive the overlay.

use super::super::rows::BUTTON_SIDE;
use super::super::{is_on_page, state};
use super::{data, progress_label, refresh_status};
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{ImportFileKind, ImportProgress, ImportSessionId, Reply, UserFile};
use kisa_kit::paint::radius;
use kisa_kit::popup::{dialog_backdrop, dialog_layer, dialog_panel};
use kisa_kit::spinner::spinner;
use kisa_kit::ui::button::{Button, Variant};
use kisa_kit::ui::dialog::{dialog_description, dialog_footer, dialog_title};
use kisa_kit::ui::toast::{Toast, ToastKind};
use kisa_kit::{Look, font, motion::secs};
use rune::{Align, El, Tx, col, el, row, text};
use rune_headless::Dialog;
use std::path::PathBuf;

#[derive(Default)]
pub(super) struct Import {
    /// `None` until the engine has begun one.
    session: Option<ImportSessionId>,
    database: Option<String>,
    key: Option<String>,
    selecting: Option<ImportFileKind>,
    /// The file that is held over the window would go here.
    hovered: Option<ImportFileKind>,
    is_running: bool,
}

impl Import {
    pub fn is_running(&self) -> bool {
        self.is_running
    }

    fn name(&self, kind: ImportFileKind) -> Option<&str> {
        match kind {
            ImportFileKind::Database => self.database.as_deref(),
            ImportFileKind::RecoveryKey => self.key.as_deref(),
        }
    }

    fn can_start(&self) -> bool {
        self.session.is_some()
            && self.database.is_some()
            && self.key.is_some()
            && self.selecting.is_none()
    }
}

/// The import, if it is still the one of this session.
fn of_session<'a>(ui: &'a mut Ui, session: &ImportSessionId) -> Option<&'a mut Import> {
    let import = data(ui).import.as_mut();
    import.filter(|import| import.session.as_ref() == Some(session))
}

pub(in crate::settings) fn open(ui: &mut Ui) {
    let page = data(ui);
    page.import = Some(Import::default());
    page.progress = None;
    let visit = state(ui).visit;
    // Each overlay is a new one, which a late answer must not take for its own.
    data(ui).attempt += 1;
    let attempt = data(ui).attempt;
    ui.ask(
        MAIN,
        |service, done| service.begin_database_import(done),
        move |ui, reply, tx| {
            let is_current =
                is_on_page(ui, visit) && data(ui).attempt == attempt && data(ui).import.is_some();
            match reply {
                Ok(session) if is_current => {
                    if let Some(import) = &mut data(ui).import {
                        import.session = Some(session);
                    }
                }
                Ok(session) => cancel_session(ui, session),
                Err(error) if is_current => {
                    data(ui).import = None;
                    ui.show_error(MAIN, error.message(), tx);
                }
                Err(_) => {}
            }
        },
    );
}

/// Tells the engine to forget the files of a session nobody sees any more.
fn cancel_session(ui: &mut Ui, session: ImportSessionId) {
    ui.ask(
        MAIN,
        move |service, done| service.cancel_database_import(session, done),
        |ui, reply: Reply<()>, tx| {
            if let Err(error) = reply {
                ui.show_error(MAIN, error.message(), tx);
            }
        },
    );
}

/// Ends the import unless the engine is at work on it already.
pub(in crate::settings) fn abandon(ui: &mut Ui) {
    let state = data(ui);
    if state.import.as_ref().is_none_or(Import::is_running) {
        return;
    }
    state.progress = None;
    if let Some(session) = state.import.take().and_then(|import| import.session) {
        cancel_session(ui, session);
    }
}

fn select(ui: &mut Ui, kind: ImportFileKind) {
    ask_file(ui, kind, move |ui, session, then| {
        ui.ask(
            MAIN,
            move |service, done| service.select_database_import_file(session, kind, done),
            then,
        );
    });
}

pub(in crate::settings) fn dropped(
    ui: &mut Ui,
    kind: ImportFileKind,
    paths: &[PathBuf],
    tx: &mut Tx,
) {
    let Some(path) = paths.first() else {
        return;
    };
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_lowercase();
    let (is_right, message) = match kind {
        ImportFileKind::Database => (
            ["db", "sqlite", "sqlite3"].contains(&extension.as_str()),
            "Drop a .sqlite, .sqlite3, or .db database",
        ),
        ImportFileKind::RecoveryKey => (extension == "kisa-key", "Drop a .kisa-key recovery key"),
    };
    let file = UserFile::from_a_file_the_user_picked_dropped_or_pasted(path.clone(), "");
    let (true, Ok(file)) = (is_right, file) else {
        ui.show_error(MAIN, message, tx);
        return;
    };
    ask_file(ui, kind, move |ui, session, then| {
        ui.ask(
            MAIN,
            move |service, done| service.drop_database_import_file(session, kind, file, done),
            then,
        );
    });
}

type TakeName = Box<dyn FnOnce(&mut Ui, Reply<Option<String>>, &mut Tx) + Send>;

fn ask_file(
    ui: &mut Ui,
    kind: ImportFileKind,
    ask: impl FnOnce(&mut Ui, ImportSessionId, TakeName),
) {
    let Some(import) = &mut data(ui).import else {
        return;
    };
    let Some(session) = import.session.clone() else {
        return;
    };
    import.selecting = Some(kind);
    let of = session.clone();
    ask(
        ui,
        session,
        Box::new(move |ui, reply, tx| {
            let Some(import) = of_session(ui, &of) else {
                return;
            };
            if import.selecting == Some(kind) {
                import.selecting = None;
            }
            match reply {
                Ok(Some(name)) => match kind {
                    ImportFileKind::Database => import.database = Some(name),
                    ImportFileKind::RecoveryKey => import.key = Some(name),
                },
                Ok(None) => {}
                Err(error) => ui.show_error(MAIN, error.message(), tx),
            }
        }),
    );
}

fn start(ui: &mut Ui, _: &mut Tx) {
    let page = data(ui);
    let Some(import) = page.import.as_mut().filter(|import| import.can_start()) else {
        return;
    };
    let Some(session) = import.session.clone() else {
        return;
    };
    import.is_running = true;
    page.progress = None;
    let visit = state(ui).visit;
    ui.ask(
        MAIN,
        move |service, done| service.import_database(session, done),
        move |ui, reply, tx| {
            let is_here = is_on_page(ui, visit);
            if is_here {
                let page = data(ui);
                page.import = None;
                page.progress = reply.is_ok().then_some(ImportProgress::Ready);
                // The engine reports an import until the question whether to restart is answered,
                // which is when this arrives.
                refresh_status(ui);
            }
            match reply {
                Ok(()) => {
                    let toast = Toast::new(ToastKind::Success, "Database import ready")
                        .description("Restart Kisa to activate it.");
                    ui.toast(MAIN, toast, tx);
                }
                Err(error) => ui.show_error(MAIN, error.message(), tx),
            }
        },
    );
}

/// What the overlay shows of the key.
#[cfg(test)]
pub(in crate::settings) fn key_name(ui: &mut Ui) -> Option<String> {
    data(ui).import.as_ref()?.key.clone()
}

// ---------------------------------------------------------------- The overlay

/// It covers the window. Only its buttons lead out of it, and none does while the engine works.
pub(super) fn overlay(
    look: Look,
    import: &Import,
    progress: Option<ImportProgress>,
    layer: &mut Vec<El>,
) {
    let (width, height) = look.window;
    let content = if import.is_running {
        running(look, progress)
    } else {
        choosing(look, import)
    };
    let sheet = col()
        .center()
        .w(width)
        .h(height)
        .padding(24.0)
        .fill(look.theme.background)
        .child(Dialog::focus_shield())
        .child(content);
    let title = if import.is_running {
        "Importing database"
    } else {
        "Import database"
    };
    Dialog::new("database-import")
        .open(true)
        .label(title)
        .close_disabled(true)
        .click_outside(false)
        .scrim(dialog_backdrop(look))
        .layer_box(dialog_layer(look))
        .content(dialog_panel(sheet))
        .on_close_tx(|_: &mut Ui, _: &mut Tx| {})
        .build(layer);
}

fn running(look: Look, progress: Option<ImportProgress>) -> El {
    let message = progress.map_or("Starting the database import…", progress_label);
    col()
        .items_center()
        .gap(16.0)
        .max_w(320.0)
        .child(
            spinner(look, 20.0)
                .color(look.theme.foreground)
                .a11y_hidden(),
        )
        .child(
            col()
                .items_center()
                .gap(6.0)
                .child(dialog_title(look, "Importing database"))
                .child(
                    dialog_description(look, message)
                        .align(Align::Center)
                        .role("status"),
                ),
        )
}

fn choosing(look: Look, import: &Import) -> El {
    let about = "Close the Kisa instance that created the database, then select it and its \
                 matching recovery key. The current database will be backed up before replacement \
                 on restart.";
    col()
        .items_stretch()
        .w_full()
        .max_w(512.0)
        .gap(20.0)
        .child(
            col()
                .items_center()
                .gap(6.0)
                .child(dialog_title(look, "Import database"))
                .child(dialog_description(look, about).align(Align::Center)),
        )
        .child(
            col()
                .items_stretch()
                .gap(12.0)
                .child(file_row(look, import, ImportFileKind::Database, "Database"))
                .child(file_row(look, import, ImportFileKind::RecoveryKey, "Key")),
        )
        .child(dialog_footer([
            Button::new("database-import-cancel")
                .label("Cancel")
                .variant(Variant::Secondary)
                .on_press(|ui: &mut Ui, _: &mut Tx| abandon(ui))
                .build(look),
            Button::new("database-import-start")
                .label("Start import")
                .disabled(!import.can_start())
                .on_press(start)
                .build(look),
        ]))
}

fn file_row(look: Look, import: &Import, kind: ImportFileKind, label: &str) -> El {
    let theme = look.theme;
    let name = import.name(kind);
    let is_disabled = import.session.is_none() || import.selecting.is_some();
    let ease = look.motion.css_transition(secs::DEFAULT);
    let button = Button::new(format!("database-import-{label}"))
        .label(if name.is_none() {
            format!("Select {label}")
        } else {
            "Change".to_owned()
        })
        .variant(Variant::Outline)
        .disabled(is_disabled)
        .on_press(move |ui: &mut Ui, _: &mut Tx| select(ui, kind));
    let button = if import.selecting == Some(kind) {
        button
            .px(BUTTON_SIDE)
            .start(spinner(look, 14.0).color(theme.foreground))
    } else {
        button
    };
    let mut line = text(name.unwrap_or("Select a file or drop it here").to_owned())
        .font(font::XS_RELAXED)
        .color(theme.muted_foreground)
        .truncate();
    if let Some(name) = name {
        line = line.help_when_truncated(name);
    }
    let mut row = row()
        .key(format!("database-import-row-{label}"))
        .items_center()
        .justify_between()
        .gap(16.0)
        .padding(13.0)
        .radius(radius::LG)
        .border(1.0, theme.border)
        .role("group")
        .label(label.to_owned())
        .child(kisa_kit::island::shown(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(radius::LG)
                .fill(theme.muted)
                .inert(),
            import.hovered == Some(kind),
            ease,
        ))
        .child(
            col()
                .items_stretch()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .child(
                    text(label.to_owned())
                        .font(font::medium(font::XS_RELAXED))
                        .color(theme.popover_foreground),
                )
                .child(line),
        )
        .child(button.build(look));
    if !is_disabled {
        row = row
            .on_drop_files(move |ui: &mut Ui, paths: &[PathBuf], tx: &mut Tx| {
                hover(ui, kind, false);
                dropped(ui, kind, paths, tx);
            })
            .on_drop_hover(move |ui: &mut Ui, is_over: bool, _: &mut Tx| hover(ui, kind, is_over));
    }
    row
}

fn hover(ui: &mut Ui, kind: ImportFileKind, is_over: bool) {
    if let Some(import) = &mut data(ui).import {
        if is_over {
            import.hovered = Some(kind);
        } else if import.hovered == Some(kind) {
            import.hovered = None;
        }
    }
}
