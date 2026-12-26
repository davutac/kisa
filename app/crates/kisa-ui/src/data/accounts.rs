//! The connected accounts, in the user's order.

use crate::ui::Ui;
use crate::windows::MAIN;
use crate::{compose, gate, mailbox, nav, scheduled, settings};
use kisa_contracts::{Account, AccountId, Reply};
use rune::Tx;

#[derive(Default)]
pub struct Accounts {
    list: Vec<Account>,
    /// Counts orders asked for, so that a late refusal does not undo a newer one.
    order: u64,
    /// Whether the data behind the login has been asked for.
    loaded: bool,
}

impl Accounts {
    pub fn all(&self) -> &[Account] {
        &self.list
    }

    pub fn ids(&self) -> Vec<AccountId> {
        self.list
            .iter()
            .map(|account| account.account_id.clone())
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn get(&self, account_id: &AccountId) -> Option<&Account> {
        self.list
            .iter()
            .find(|account| account.account_id == *account_id)
    }

    pub fn contains(&self, account_id: &AccountId) -> bool {
        self.get(account_id).is_some()
    }

    /// The accounts a scope covers: one, or every one for `None`. An account that is gone covers
    /// itself, so that its last rows do not turn into everybody's.
    pub fn scope(&self, selected: Option<&AccountId>) -> Vec<AccountId> {
        selected.map_or_else(|| self.ids(), |account_id| vec![account_id.clone()])
    }
}

/// The engine's list is new: at start, or after connecting, disconnecting or renaming.
pub fn set(ui: &mut Ui, accounts: Vec<Account>, tx: &mut Tx) {
    ui.data.accounts.list = accounts;
    let ids = ui.data.accounts.ids();
    ui.prefs.accounts_changed(ids);

    if !ui.data.accounts.is_empty() && !ui.data.accounts.loaded {
        ui.data.accounts.loaded = true;
        super::load_mail(ui);
    }
    super::labels::accounts_changed(ui);
    super::unread::accounts_changed(ui);
    super::summaries::accounts_changed(ui);
    crate::reader::ahead::forget(ui);
    super::scheduled::reload(ui);
    scheduled::accounts_changed(ui, tx);
    nav::accounts_changed(ui, tx);
    mailbox::accounts_changed(ui, tx);
    compose::accounts_changed(ui, tx);
    settings::accounts_changed(ui, tx);
    gate::accounts_changed(ui);
    // After the conversations of accounts that are gone have closed.
    crate::reply::accounts_changed(ui);
}

pub(crate) fn changed(ui: &mut Ui, reply: Reply<Vec<Account>>, tx: &mut Tx) {
    match reply {
        Ok(accounts) => set(ui, accounts, tx),
        Err(error) => ui.show_error(MAIN, error.message().to_owned(), tx),
    }
}

/// Shows the accounts in a new order at once and tells the engine. A refusal brings back the order
/// the engine has.
pub fn reorder(ui: &mut Ui, order: &[AccountId]) {
    let previous = ui.data.accounts.list.clone();
    let place = |account: &Account| {
        order
            .iter()
            .position(|account_id| *account_id == account.account_id)
            .unwrap_or(order.len())
    };
    ui.data.accounts.list.sort_by_key(place);
    ui.data.accounts.order += 1;
    let number = ui.data.accounts.order;
    let ids = ui.data.accounts.ids();

    ui.ask(
        MAIN,
        |service, done| service.reorder_accounts(ids, done),
        move |ui, reply, tx| {
            let Err(error) = reply else { return };
            if number != ui.data.accounts.order {
                return;
            }
            ui.show_error(MAIN, error.message().to_owned(), tx);
            ui.ask(
                MAIN,
                |service, done| service.list_accounts(done),
                move |ui, reply, _| {
                    if number == ui.data.accounts.order {
                        ui.data.accounts.list = reply.unwrap_or(previous);
                    }
                },
            );
        },
    );
}
