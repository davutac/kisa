//! Each connected account's label catalog.

use super::label_names;
use super::label_rows::{self, LabelRow};
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{AccountId, Label, LabelCatalog, LabelColor, LabelKind};
use kisa_shared::dates::Locale;
use kisa_text::collate::Collation;
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Loading,
    Ready,
    Unavailable,
}

/// An account's labels, and what the views read of them in every frame, worked out once.
struct Known {
    catalog: LabelCatalog,
    rows: Vec<LabelRow>,
    /// By the exact name.
    colors: HashMap<String, LabelColor>,
    names: HashSet<String>,
    /// The user's labels, by [`label_key`].
    keys: HashSet<String>,
}

impl Known {
    fn new(account_id: &AccountId, mut catalog: LabelCatalog, order: &Collation) -> Self {
        label_names::sort_catalog(order, &mut catalog.labels);
        let labels = &catalog.labels;
        let colored = labels
            .iter()
            .filter_map(|label| Some((label.name.clone(), label.color.clone()?)));
        let users = labels.iter().filter(|label| label.kind == LabelKind::User);
        Self {
            rows: label_rows::of_account(account_id, labels, order),
            colors: colored.collect(),
            names: labels.iter().map(|label| label.name.clone()).collect(),
            keys: users.map(|label| label_key(&label.name)).collect(),
            catalog,
        }
    }
}

#[derive(Default)]
pub struct Labels {
    catalogs: HashMap<AccountId, Known>,
    /// The user's language never changes while the app runs.
    order: OnceCell<Collation>,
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
            .map_or(&[], |known| &known.catalog.labels)
    }

    pub fn catalog(&self, account_id: &AccountId) -> Option<&LabelCatalog> {
        self.catalogs.get(account_id).map(|known| &known.catalog)
    }

    /// The user's labels as the sidebar lists them.
    pub fn rows(&self, account_id: &AccountId) -> &[LabelRow] {
        self.catalogs
            .get(account_id)
            .map_or(&[], |known| &known.rows)
    }

    /// Whether the user has a label of this [`label_key`].
    pub fn has_user_label(&self, account_id: &AccountId, key: &str) -> bool {
        self.catalogs
            .get(account_id)
            .is_some_and(|known| known.keys.contains(key))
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
        self.catalogs.get(account_id)?.colors.get(name)
    }

    fn order(&self, locale: Locale) -> &Collation {
        self.order.get_or_init(|| label_names::order(locale.tag()))
    }
}

/// The order labels are listed in for this user.
pub fn name_order(ui: &Ui) -> &Collation {
    ui.data.labels.order(ui.clock.locale())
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
    let known = Known::new(&account_id, catalog, name_order(ui));
    ui.data.labels.catalogs.insert(account_id, known);
}

/// A label the engine has just created or changed, ahead of its event.
pub fn upsert(ui: &mut Ui, account_id: &AccountId, label: Label) {
    let known = ui.data.labels.catalogs.remove(account_id);
    let Some(mut catalog) = known.map(|known| known.catalog) else {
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
            .is_some_and(|known| known.names.contains(name));
        if !is_known {
            is_new |= labels.attempted.insert((account_id.clone(), name.clone()));
        }
    }
    if is_new {
        load(ui, account_id.clone());
    }
}
