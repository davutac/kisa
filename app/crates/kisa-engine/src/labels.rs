//! An account's labels: listing, creating, renaming and deleting them.

use kisa_contracts::{
    Label, LabelBackground, LabelCatalog, LabelId, LabelKind, LabelUpdate, NewLabel,
};
use kisa_db::Lane;
use kisa_mail::ids::AccountId;
use kisa_mail::labels::LabelResult;
use kisa_mail::store::DialectKind;
use kisa_store::reads::read_label_catalog;
use kisa_store::sql::execute;

use crate::Engine;
use crate::actions::Change;
use crate::error::EngineError;
use crate::worker::SyncSource;

impl Engine {
    pub async fn list_labels(&self, account_id: &AccountId) -> Result<LabelCatalog, EngineError> {
        Ok(read_label_catalog(self.db(), account_id).await?)
    }

    /// Every sync lists the server's labels, so this asks for one. The catalog answered is what
    /// the cache has now; an event says when that changes.
    pub async fn sync_labels(&self, account_id: &AccountId) -> Result<LabelCatalog, EngineError> {
        self.request_sync(Some(account_id), SyncSource::Automatic);

        self.list_labels(account_id).await
    }

    pub async fn create_label(&self, label: NewLabel) -> Result<Label, EngineError> {
        let created = self
            .change_labels(&label.account_id, Change::CreateLabel { name: label.name })
            .await?;

        self.finish_label(&label.account_id, created, label.color)
            .await
    }

    pub async fn update_label(&self, update: LabelUpdate) -> Result<Label, EngineError> {
        let change = Change::RenameLabel {
            label_id: update.label_id,
            name: update.name,
        };
        let renamed = self.change_labels(&update.account_id, change).await?;

        self.finish_label(&update.account_id, renamed, update.color)
            .await
    }

    pub async fn delete_label(
        &self,
        account_id: &AccountId,
        label_id: LabelId,
    ) -> Result<(), EngineError> {
        self.change_labels(account_id, Change::DeleteLabel { label_id })
            .await?;

        Ok(())
    }

    async fn change_labels(
        &self,
        account_id: &AccountId,
        change: Change,
    ) -> Result<Option<LabelResult>, EngineError> {
        let id = account_id.clone();

        self.run_account_work(account_id, |engine| async move {
            let account = engine.require_account(&id).await?;
            let is_rename = matches!(change, Change::RenameLabel { .. });
            let label = engine.change(&account, change).await?;
            engine.publish_label_catalog_changed(&id);

            if is_rename && account.dialect == DialectKind::Gmail {
                // The rename leaves the labels of cached mail to be read again, which the
                // background does.
                engine.request_sync(Some(&id), SyncSource::Automatic);
            }

            Ok(label)
        })
        .await
    }

    /// Saves the colour, when one was chosen, and answers the label as the catalog has it.
    async fn finish_label(
        &self,
        account_id: &AccountId,
        label: Option<LabelResult>,
        color: Option<LabelBackground>,
    ) -> Result<Label, EngineError> {
        let label = label.ok_or(EngineError::Unforeseen)?;

        if let Some(color) = color {
            self.save_label_color(account_id, &label.id, color).await?;
        }

        let catalog = self.list_labels(account_id).await?;

        Ok(catalog
            .labels
            .into_iter()
            .find(|listed| listed.id == label.id)
            .unwrap_or(Label {
                color: None,
                id: label.id,
                kind: LabelKind::User,
                name: label.name,
                thread_count: None,
            }))
    }

    /// Colours are Kisa's own; IMAP has nowhere to keep them.
    async fn save_label_color(
        &self,
        account_id: &AccountId,
        label_id: &LabelId,
        color: LabelBackground,
    ) -> Result<(), EngineError> {
        let (account_id, label_id) = (account_id.clone(), label_id.clone());

        self.db()
            .write(
                Lane::Foreground,
                "Could not save the label colour",
                move |transaction, _| {
                    execute(
                        transaction,
                        "UPDATE mail_labels SET background_color = ?3, text_color = NULL
                         WHERE account_id = ?1 AND label_id = ?2",
                        [account_id.as_str(), label_id.as_str(), color.as_str()],
                    )
                },
            )
            .await?;

        Ok(())
    }
}
