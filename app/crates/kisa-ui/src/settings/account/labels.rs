//! The labels of an account: how many, each to edit or delete, and one more.

use super::super::rows::{build, busy_icon, quiet};
use super::super::target::Setting;
use super::super::{is_on_page, state};
use super::{titled, view};
use crate::data::labels::set_catalog;
use crate::labels::{Badge, Request, ask_to_delete, deleting, open_dialog};
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{AccountId, Label};
use kisa_kit::Look;
use kisa_kit::icons::lucide::{PLUS, REFRESH_CW};
use kisa_kit::ui::button::{Button, Variant};
use kisa_kit::ui::toast::{Toast, ToastKind};
use rune::{El, Tx, row as line};

pub(super) fn row(ui: &Ui, look: Look, account_id: &AccountId) -> El {
    let catalog = ui.data.labels.catalog(account_id);
    let is_syncing = ui.main().settings.view.account.is_syncing_labels;
    let going = deleting(ui, MAIN);
    let is_busy = is_syncing || going.is_some();
    let labels: Vec<&Label> = ui.data.labels.of_user(account_id).collect();

    let mut description = match (catalog, labels.len()) {
        (None, _) => "Loading labels…".to_owned(),
        (_, 1) => "1 label of your own".to_owned(),
        (_, count) => format!("{count} labels of your own"),
    };
    if let Some(at) = catalog.and_then(|catalog| catalog.synced_at) {
        let date = ui.clock.dates().detailed_mail_date(at, ui.clock.now());
        description.push_str(" · last synced: ");
        description.push_str(&date);
    }

    let badges = labels.into_iter().map(|label| {
        let (edited, removed) = (label.clone(), label.clone());
        let (edits, deletes) = (account_id.clone(), account_id.clone());
        Badge::new(format!("settings-label-{}", label.id.as_str()), &label.name)
            .color(label.color.as_ref())
            .max_width(192.0)
            .disabled(is_busy)
            .removing(going.is_some_and(|(account, id)| account == account_id && *id == label.id))
            .on_press(
                format!("Edit {} for {account_id}", label.name),
                move |ui: &mut Ui, tx: &mut Tx| {
                    open(ui, edits.clone(), Some(edited.clone()), tx);
                },
            )
            .on_remove(
                format!("Delete {} for {account_id}", label.name),
                move |ui: &mut Ui, _: &mut Tx| {
                    ask_to_delete(ui, MAIN, deletes.clone(), removed.clone());
                },
            )
            .build(ui, MAIN, look)
    });
    let badges = line()
        .flex_wrap()
        .items_center()
        .gaps(4.0, 4.0)
        .pt(4.0)
        .children(badges);

    let (creates, syncs) = (account_id.clone(), account_id.clone());
    let create = Button::icon_only(
        "account-create-label",
        format!("Create label for {account_id}"),
        &PLUS,
    )
    .variant(Variant::Secondary)
    .disabled(catalog.is_none() || is_busy)
    .on_press(move |ui: &mut Ui, tx: &mut Tx| open(ui, creates.clone(), None, tx))
    .build(look)
    .help("Create label");
    let sync = busy_icon(
        look,
        Button::new("account-sync-labels")
            .label("Sync")
            .name(format!("Sync labels for {account_id}"))
            .variant(Variant::Secondary),
        &REFRESH_CW,
        is_syncing,
    )
    .disabled(is_busy)
    .on_press(quiet(move |ui| sync(ui, &syncs)))
    .build(look);
    build(
        ui,
        look,
        Setting::Labels,
        titled(look, "Labels", &description)
            .child(badges)
            .action(create)
            .action(sync),
    )
}

/// The dialog itself puts what it saved into the catalog.
fn open(ui: &mut Ui, account_id: AccountId, label: Option<Label>, tx: &mut Tx) {
    let request = Request {
        account_id,
        label,
        on_saved: None,
    };
    open_dialog(ui, MAIN, request, tx);
}

fn sync(ui: &mut Ui, account_id: &AccountId) {
    view(ui).is_syncing_labels = true;
    let visit = state(ui).visit;
    let (asked, account_id) = (account_id.clone(), account_id.clone());
    ui.ask(
        MAIN,
        |service, done| service.sync_labels(asked, done),
        move |ui, reply, tx| {
            if is_on_page(ui, visit) {
                view(ui).is_syncing_labels = false;
            }
            match reply {
                Ok(catalog) => {
                    // An account disconnected meanwhile must not leave its labels behind.
                    if ui.data.accounts.contains(&account_id) {
                        set_catalog(ui, account_id, catalog);
                    }
                    let toast = Toast::new(ToastKind::Success, "Labels synced");
                    ui.toast(MAIN, toast, tx);
                }
                Err(error) => ui.show_error(MAIN, error.message(), tx),
            }
        },
    );
}
