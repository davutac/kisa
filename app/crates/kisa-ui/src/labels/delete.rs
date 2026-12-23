//! Deleting a label, which changes the mail server and cannot be undone.

use crate::data::labels::set_catalog;
use crate::ui::Ui;
use crate::windows::WindowId;
use kisa_contracts::{AccountId, Label, LabelCatalog, LabelId};
use kisa_kit::ui::confirm::Question;
use kisa_kit::ui::toast::{Toast, ToastKind};
use rune::Tx;

/// The label being deleted from this window, from the press to the answer. Settings lets nothing
/// else happen to labels meanwhile.
pub fn deleting(ui: &Ui, win: WindowId) -> Option<(&AccountId, &LabelId)> {
    let deleting = ui.window(win)?.labels.deleting.as_ref()?;
    Some((&deleting.0, &deleting.1))
}

/// Asks before deleting a label. The number of conversations it names is the mail server's, read
/// just before, so that a partial index cannot understate it.
pub fn ask_to_delete(ui: &mut Ui, win: WindowId, account_id: AccountId, label: Label) {
    if deleting(ui, win).is_some() {
        return;
    }
    ui.window_mut(win).labels.deleting = Some((account_id.clone(), label.id.clone()));
    let account = account_id.clone();
    ui.ask(
        win,
        |service, done| service.sync_labels(account, done),
        move |ui, reply, tx| match reply {
            Ok(catalog) => ask(ui, win, account_id, &label, catalog, tx),
            Err(error) => fail(ui, win, error.message(), tx),
        },
    );
}

fn ask(
    ui: &mut Ui,
    win: WindowId,
    account_id: AccountId,
    label: &Label,
    catalog: LabelCatalog,
    tx: &mut Tx,
) {
    let found = catalog
        .labels
        .iter()
        .find(|other| other.id == label.id)
        .cloned();
    set_catalog(ui, account_id.clone(), catalog);
    let Some(found) = found else {
        let gone = format!("“{}” no longer exists", label.name);
        fail(ui, win, &gone, tx);
        return;
    };
    let count = found.thread_count.unwrap_or(0);
    let have = if count == 1 { " has" } else { "s have" };
    let question = Question::new("Delete label?")
        .subject(found.name.as_str())
        .description(format!(
            "{count} thread{have} this label. Deleting it removes the label from those threads and \
             from the mail server; for an iCloud or IMAP folder, its mail moves to Archive first. \
             This action is not reversible."
        ))
        .confirm_label("Delete label")
        .destructive()
        .on_answer(move |ui: &mut Ui, yes, _| answered(ui, win, account_id, found, yes));
    ui.window_mut(win).confirms.ask(question);
}

pub(super) fn answered(ui: &mut Ui, win: WindowId, account_id: AccountId, label: Label, yes: bool) {
    if !yes {
        ui.window_mut(win).labels.deleting = None;
        return;
    }
    let (account, id) = (account_id.clone(), label.id.clone());
    ui.ask(
        win,
        |service, done| service.delete_label(account, id, done),
        move |ui, reply, tx| {
            if let Err(error) = reply {
                fail(ui, win, error.message(), tx);
                return;
            }
            ui.window_mut(win).labels.deleting = None;
            if let Some(mut catalog) = ui.data.labels.catalog(&account_id).cloned() {
                catalog.labels.retain(|other| other.id != label.id);
                set_catalog(ui, account_id, catalog);
            }
            let message = format!("Deleted “{}”", label.name);
            ui.toast(win, Toast::new(ToastKind::Success, message), tx);
        },
    );
}

fn fail(ui: &mut Ui, win: WindowId, message: &str, tx: &mut Tx) {
    ui.window_mut(win).labels.deleting = None;
    ui.show_error(win, message, tx);
}
