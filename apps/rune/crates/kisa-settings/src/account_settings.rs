//! What one account's user chose for it, and its signature.

use std::sync::Arc;

use kisa_contracts::{
    AccountId, AccountSettings, AccountSettingsUpdate, EmailSignature, EventSink, KisaEvent, Reply,
    SignatureAssetId, SignaturePreview, SignatureVariant, StagedSignatureImage, UserFile, WindowId,
    fallback,
};
use kisa_db::rusqlite::types::Value;
use kisa_db::rusqlite::{self, Connection, OptionalExtension, Transaction, params};
use kisa_db::{Db, Lane};
use kisa_shared::signature::{normalize_signature, stored_signature};
use kisa_store::drafts::prune_unreferenced_signature_images;
use kisa_store::sql::{Id, execute, query_all, to_json};

use crate::signature_images::{NewImage, SignatureImages};
use crate::store_failure;

const NOT_SAVED: &str = "Could not save account settings";

pub struct AccountSettingsService {
    db: Db,
    events: Arc<dyn EventSink>,
    images: SignatureImages,
}

const SIGNATURE: &str = "email_signature";

/// The one column an update changes, and the picture that comes with a signature.
struct Change {
    column: &'static str,
    value: Value,
    image: Option<NewImage>,
}

impl Change {
    fn flag(column: &'static str, on: bool) -> Self {
        Self {
            column,
            value: on.into(),
            image: None,
        }
    }
}

impl AccountSettingsService {
    pub fn new(db: Db, events: Arc<dyn EventSink>) -> Self {
        Self {
            images: SignatureImages::new(db.clone()),
            db,
            events,
        }
    }

    /// Only accounts that changed something have an entry; the rest have
    /// [`AccountSettings::defaults`].
    pub async fn list(&self) -> Reply<Vec<AccountSettings>> {
        self.db
            .read(fallback::LIST_ACCOUNT_SETTINGS, read_all)
            .await
            .map_err(store_failure)
    }

    /// Gives every account's settings as they are now, and tells the windows.
    pub async fn update(
        &self,
        owner: WindowId,
        update: AccountSettingsUpdate,
    ) -> Reply<Vec<AccountSettings>> {
        update
            .validate()
            .map_err(|_| fallback::UPDATE_ACCOUNT_SETTINGS)?;

        let account_id = update.account_id().clone();
        let mut stage_id = None;
        let change = match update {
            AccountSettingsUpdate::Categorization { enabled, .. } => {
                Change::flag("categorization_enabled", enabled)
            }
            AccountSettingsUpdate::Notifications { enabled, .. } => {
                Change::flag("notifications_enabled", enabled)
            }
            AccountSettingsUpdate::SystemLabels { show, .. } => {
                Change::flag("show_system_labels", show)
            }
            AccountSettingsUpdate::Signature {
                signature, image, ..
            } => {
                let mut signature = normalize_signature(signature);
                let mut new = None;

                if let EmailSignature::Structured(signature) = &mut signature
                    && let Some(shown) = signature.image.take()
                {
                    let prepared = self
                        .images
                        .prepare(owner, &account_id, shown, image)
                        .await?;
                    signature.image = Some(prepared.image);
                    stage_id = prepared.stage_id;
                    new = prepared.new;
                }

                Change {
                    column: SIGNATURE,
                    value: to_json(&signature).into(),
                    image: new,
                }
            }
        };

        let settings = self
            .db
            .write(Lane::Foreground, NOT_SAVED, move |transaction, now| {
                save(transaction, &account_id, &change, now)?;
                read_all(transaction)
            })
            .await
            .map_err(store_failure)?;

        if let Some(stage_id) = stage_id {
            self.images.forget_staged(&stage_id);
        }

        self.events
            .send(KisaEvent::AccountSettingsChanged(Ok(settings.clone())));

        Ok(settings)
    }

    /// Whether brand-new conversations of this account may be categorized on their own.
    pub async fn is_categorization_enabled(&self, account_id: &AccountId) -> Reply<bool> {
        let account_id = account_id.clone();

        self.db
            .read(fallback::LIST_ACCOUNT_SETTINGS, move |connection| {
                connection
                    .prepare_cached(
                        "SELECT categorization_enabled FROM account_settings
                         WHERE account_email = ?1",
                    )?
                    .query_row([account_id.as_str()], |row| row.get(0))
                    .optional()
            })
            .await
            .map(Option::unwrap_or_default)
            .map_err(store_failure)
    }

    /// Deletes what is kept for an account being disconnected: its settings, its signature and
    /// every picture of it.
    pub async fn forget_account(&self, account_id: &AccountId) -> Reply<()> {
        let account_id = account_id.clone();

        self.db
            .write(
                Lane::Foreground,
                "Could not delete account settings",
                move |transaction, _| {
                    execute(
                        transaction,
                        "DELETE FROM signature_images WHERE account_email = ?1",
                        [account_id.as_str()],
                    )?;
                    execute(
                        transaction,
                        "DELETE FROM account_settings WHERE account_email = ?1",
                        [account_id.as_str()],
                    )
                    .map(drop)
                },
            )
            .await
            .map_err(store_failure)
    }

    pub async fn stage_signature_image(
        &self,
        owner: WindowId,
        file: UserFile,
    ) -> Reply<StagedSignatureImage> {
        self.images.stage(owner, file).await
    }

    pub async fn signature_image_preview(
        &self,
        account_id: AccountId,
        asset_id: SignatureAssetId,
        variant: SignatureVariant,
    ) -> Reply<SignaturePreview> {
        self.images.preview(account_id, asset_id, variant).await
    }

    /// Lets go of the images a window uploaded and did not save.
    pub fn window_closed(&self, window: WindowId) {
        self.images.release(window);
    }
}

fn save(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    change: &Change,
    now: i64,
) -> rusqlite::Result<()> {
    if let Some(image) = &change.image {
        image.insert(transaction, account_id, now)?;
    }

    // The columns left out take their defaults, which are those of an account without a row.
    let column = change.column;
    execute(
        transaction,
        &format!(
            "INSERT INTO account_settings (account_email, {column}, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT (account_email) DO UPDATE SET
               {column} = excluded.{column}, updated_at = excluded.updated_at"
        ),
        params![account_id.as_str(), change.value, now],
    )?;

    if column == SIGNATURE {
        prune_unreferenced_signature_images(transaction, account_id)?;
    }

    Ok(())
}

fn read_all(connection: &Connection) -> rusqlite::Result<Vec<AccountSettings>> {
    query_all(
        connection,
        "SELECT account_email, categorization_enabled, email_signature, notifications_enabled,
           show_system_labels
         FROM account_settings",
        [],
        |row| {
            let Id(account_id) = row.get(0)?;

            Ok(AccountSettings {
                account_id,
                categorization_enabled: row.get(1)?,
                email_signature: stored_signature(&row.get::<_, String>(2)?),
                notifications_enabled: row.get(3)?,
                show_system_labels: row.get(4)?,
            })
        },
    )
}
