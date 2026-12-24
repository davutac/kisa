//! Each account's own settings: signature, notifications, automatic labels.

use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{AccountId, AccountSettings, Reply};

#[derive(Default)]
pub struct AllAccountSettings(Vec<AccountSettings>);

impl AllAccountSettings {
    /// An account keeps the defaults until something is changed, so one without a row is not one
    /// that is missing.
    pub fn of(&self, account_id: &AccountId) -> AccountSettings {
        self.0
            .iter()
            .find(|settings| settings.account_id == *account_id)
            .cloned()
            .unwrap_or_else(|| AccountSettings::defaults(account_id.clone()))
    }

    /// One switch of [`of`](Self::of), which copies the signature too: every row asks for this.
    pub fn shows_system_labels(&self, account_id: &AccountId) -> bool {
        self.0
            .iter()
            .find(|settings| settings.account_id == *account_id)
            .map_or_else(
                || AccountSettings::defaults(account_id.clone()).show_system_labels,
                |settings| settings.show_system_labels,
            )
    }

    /// The accounts that have changed something.
    pub fn stored(&self) -> &[AccountSettings] {
        &self.0
    }
}

pub(crate) fn load(ui: &Ui) {
    ui.ask(
        MAIN,
        |service, done| service.list_account_settings(done),
        |ui, reply, _| changed(ui, reply),
    );
}

/// Takes the engine's list. Its event brings one after every change, so whoever asked for the change
/// only has to show a refusal. A failed read keeps what is there.
pub fn changed(ui: &mut Ui, reply: Reply<Vec<AccountSettings>>) {
    if let Ok(settings) = reply {
        ui.data.account_settings.0 = settings;
    }
}
