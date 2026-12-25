//! The list of accounts, and forgetting one.

use kisa_contracts::{Account, AccountId, DisplayName, IndexProgress, KisaEvent, Reply, fallback};
use kisa_text::whitespace::trim;

use super::FakeWorld;

impl FakeWorld {
    pub(super) fn accounts_changed(&mut self) -> Vec<Account> {
        self.emit(KisaEvent::AccountsChanged(Ok(self.accounts.clone())));
        self.accounts.clone()
    }

    pub fn reorder_accounts(&mut self, order: &[AccountId]) -> Reply<()> {
        let mut wanted: Vec<_> = order.to_vec();
        let mut connected: Vec<_> = self
            .accounts
            .iter()
            .map(|account| account.account_id.clone())
            .collect();
        wanted.sort();
        connected.sort();

        if wanted != connected {
            return Err("Account order did not match connected accounts".into());
        }

        self.accounts
            .sort_by_key(|account| order.iter().position(|id| *id == account.account_id));

        Ok(())
    }

    pub fn rename_account(
        &mut self,
        account_id: &AccountId,
        name: &DisplayName,
    ) -> Reply<Vec<Account>> {
        let account = self
            .accounts
            .iter_mut()
            .find(|account| account.account_id == *account_id)
            .ok_or("That account is no longer connected")?;
        let name = trim(name.as_str());
        account.display_name = (!name.is_empty()).then(|| name.to_owned());

        Ok(self.accounts_changed())
    }

    /// Forgets an account and everything stored for it. Templates stay, without an account.
    pub fn disconnect(&mut self, account_id: &AccountId) -> Vec<Account> {
        self.accounts
            .retain(|account| account.account_id != *account_id);
        self.stop_sends_of(account_id);
        self.messages
            .retain(|message| message.account_id != *account_id);
        self.labels.retain(|label| label.account_id != *account_id);
        self.forget_progress_of(account_id);
        self.forget_scheduled_of(account_id);
        self.forget_settings_of(account_id);
        self.drafts
            .retain(|draft| draft.input.account_id.as_ref() != Some(account_id));
        self.trusted
            .retain(|sender| sender.account_id != *account_id);
        self.detach_templates_of(account_id);
        self.forget_style_examples_of(account_id);

        self.accounts_changed()
    }

    fn forget_progress_of(&mut self, account_id: &AccountId) {
        let of_others = |progress: &IndexProgress| -> bool { progress.account_id != *account_id };
        self.progress.retain(of_others);
        self.emit(KisaEvent::IndexProgressChanged(self.progress.clone()));

        if self.syncing.contains(account_id) {
            let mut syncing = self.syncing.clone();
            syncing.retain(|syncing| syncing != account_id);
            self.set_syncing(syncing);
        }
    }

    /// A held message of the account does not leave any more.
    fn stop_sends_of(&mut self, account_id: &AccountId) {
        while let Some(held) = self.take_held_of(account_id) {
            self.answer(held, Err(fallback::SEND_MESSAGE.into()));
        }
    }
}
