//! Each connected account's label catalog.

use super::label_names;
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{AccountId, Label, LabelCatalog, LabelColor, LabelKind};
use kisa_text::collate::Collation;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Loading,
    Ready,
    Unavailable,
}

#[derive(Default)]
pub struct Labels {
    catalogs: HashMap<AccountId, LabelCatalog>,
    statuses: HashMap<AccountId, Status>,
    in_flight: HashSet<AccountId>,
    /// Names a conversation carried that no catalog knew. Each is asked about once.
    attempted: HashSet<(AccountId, String)>,
}

/// How labels are compared: without regard to case or the space around them, so accounts that differ
/// only in that share one row.
pub fn label_key(label: &str) -> String {
    label.trim().to_lowercase()
}

impl Labels {
    /// System labels first, then by name. Empty until the catalog is read.
    pub fn of(&self, account_id: &AccountId) -> &[Label] {
        self.catalogs
            .get(account_id)
            .map_or(&[], |catalog| &catalog.labels)
    }

    pub fn catalog(&self, account_id: &AccountId) -> Option<&LabelCatalog> {
        self.catalogs.get(account_id)
    }

    pub fn status(&self, account_id: &AccountId) -> Option<Status> {
        self.statuses.get(account_id).copied()
    }

    /// The labels the user made, for pickers.
    pub fn of_user(&self, account_id: &AccountId) -> impl Iterator<Item = &Label> {
        self.of(account_id)
            .iter()
            .filter(|label| label.kind == LabelKind::User)
    }

    /// By the exact name a conversation carries.
    pub fn color(&self, account_id: &AccountId, name: &str) -> Option<&LabelColor> {
        self.of(account_id)
            .iter()
            .rev()
            .filter(|label| label.name == name)
            .find_map(|label| label.color.as_ref())
    }

    fn set(&mut self, account_id: AccountId, mut catalog: LabelCatalog, order: &Collation) {
        label_names::sort_catalog(order, &mut catalog.labels);
        self.catalogs.insert(account_id, catalog);
    }
}

/// The order labels are listed in for this user.
pub fn name_order(ui: &Ui) -> Collation {
    label_names::order(ui.clock.locale().tag())
}

pub(super) fn accounts_changed(ui: &mut Ui) {
    let ids = ui.data.accounts.ids();
    let labels = &mut ui.data.labels;
    labels.catalogs.retain(|id, _| ids.contains(id));
    labels.statuses.retain(|id, _| ids.contains(id));
    for account_id in ids {
        load(ui, account_id);
    }
}

/// The engine says an account's labels changed.
pub(crate) fn changed(ui: &mut Ui, account_id: AccountId) {
    if ui.data.accounts.contains(&account_id) {
        load(ui, account_id);
    }
}

fn load(ui: &mut Ui, account_id: AccountId) {
    if !ui.data.labels.in_flight.insert(account_id.clone()) {
        return;
    }
    ui.data
        .labels
        .statuses
        .insert(account_id.clone(), Status::Loading);
    let asked = account_id.clone();
    ui.ask(
        MAIN,
        |service, done| service.list_labels(asked, done),
        move |ui, reply, tx| {
            ui.data.labels.in_flight.remove(&account_id);
            // Disconnected in the meantime: nothing of it may come back.
            if !ui.data.accounts.contains(&account_id) {
                return;
            }
            // Labels only decorate mail, so a failure says nothing. Sync now is the retry.
            let status = match reply {
                Ok(catalog) => {
                    set_catalog(ui, account_id.clone(), catalog);
                    Status::Ready
                }
                Err(_) => Status::Unavailable,
            };
            ui.data.labels.statuses.insert(account_id, status);
            crate::nav::labels_changed(ui, tx);
        },
    );
}

/// A catalog the engine answered with, as `sync_labels` does.
pub fn set_catalog(ui: &mut Ui, account_id: AccountId, catalog: LabelCatalog) {
    let order = name_order(ui);
    ui.data.labels.set(account_id, catalog, &order);
}

/// A label the engine has just created or changed, ahead of its event.
pub fn upsert(ui: &mut Ui, account_id: &AccountId, label: Label) {
    let Some(mut catalog) = ui.data.labels.catalogs.remove(account_id) else {
        return;
    };
    catalog.labels.retain(|other| other.id != label.id);
    catalog.labels.push(label);
    set_catalog(ui, account_id.clone(), catalog);
}

/// Reads the catalog again if mail carries a name it does not know, once per name. The list and the
/// reader call it for what they are about to show, from where the mail arrives and not from a view.
pub fn ensure<'a>(
    ui: &mut Ui,
    account_id: &AccountId,
    names: impl IntoIterator<Item = &'a String>,
) {
    let labels = &mut ui.data.labels;
    let mut is_new = false;
    for name in names {
        let is_known = labels
            .catalogs
            .get(account_id)
            .is_some_and(|catalog| catalog.labels.iter().any(|label| label.name == *name));
        if !is_known {
            is_new |= labels.attempted.insert((account_id.clone(), name.clone()));
        }
    }
    if is_new {
        load(ui, account_id.clone());
    }
}
