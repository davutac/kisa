//! Settings of single accounts. Only an account that changed something has a row; the interface
//! fills in the defaults for the others.

use kisa_contracts::{
    AccountId, AccountSettings, AccountSettingsUpdate, EmailSignature, KisaEvent, Reply, WindowId,
    fallback,
};
use kisa_shared::signature::normalize_signature;

use super::FakeWorld;

impl FakeWorld {
    pub fn account_settings(&self) -> Vec<AccountSettings> {
        self.settings.clone()
    }

    pub fn update_account_settings(
        &mut self,
        owner: WindowId,
        update: AccountSettingsUpdate,
    ) -> Reply<Vec<AccountSettings>> {
        self.enter(owner, fallback::SIGNATURE_IMAGE_UPLOAD_UNAVAILABLE)?;

        if !self.has_account(update.account_id()) {
            return Err(fallback::UPDATE_ACCOUNT_SETTINGS.into());
        }

        match update {
            AccountSettingsUpdate::Categorization {
                account_id,
                enabled,
            } => self.settings_of(&account_id).categorization_enabled = enabled,
            AccountSettingsUpdate::Notifications {
                account_id,
                enabled,
            } => self.settings_of(&account_id).notifications_enabled = enabled,
            AccountSettingsUpdate::SystemLabels { account_id, show } => {
                self.settings_of(&account_id).show_system_labels = show;
            }
            AccountSettingsUpdate::Signature {
                account_id,
                signature,
                image,
            } => {
                let mut signature = normalize_signature(signature);

                if let EmailSignature::Structured(structured) = &mut signature
                    && let Some(shown) = structured.image.take()
                {
                    structured.image =
                        Some(self.save_signature_image(owner, &account_id, shown, image)?);
                }

                self.settings_of(&account_id).email_signature = signature;
            }
        }

        self.emit(KisaEvent::AccountSettingsChanged(Ok(self.settings.clone())));

        Ok(self.settings.clone())
    }

    /// The account's row, made from the defaults when it has none.
    pub fn settings_of(&mut self, account_id: &AccountId) -> &mut AccountSettings {
        let index = self
            .settings
            .iter()
            .position(|settings| settings.account_id == *account_id)
            .unwrap_or_else(|| {
                self.settings
                    .push(AccountSettings::defaults(account_id.clone()));
                self.settings.len() - 1
            });

        &mut self.settings[index]
    }

    pub(super) fn forget_settings_of(&mut self, account_id: &AccountId) {
        self.settings
            .retain(|settings| settings.account_id != *account_id);
        self.signature_images.forget(account_id);
    }
}
