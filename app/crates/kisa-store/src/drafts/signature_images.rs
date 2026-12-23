//! Which stored signature images are still needed.

use kisa_contracts::{AccountId, EmailSignature};
use rusqlite::{OptionalExtension, Transaction, params};

use crate::sql::{execute, query_all, to_json};

/// Deletes an account's signature images that neither its current signature nor a draft uses. A
/// scheduled message keeps its image until it is sent.
pub fn prune_unreferenced_signature_images(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
) -> rusqlite::Result<()> {
    let current: Option<String> = transaction
        .prepare_cached("SELECT email_signature FROM account_settings WHERE account_email = ?1")?
        .query_row([account_id.as_str()], |row| row.get(0))
        .optional()?;
    let mut needed: Vec<String> = query_all(
        transaction,
        "SELECT d.signature_snapshot ->> '$.imageAssetId'
         FROM mail_drafts d
         LEFT JOIN scheduled_messages s ON s.draft_id = d.id
         WHERE d.account_email = ?1
           AND (s.status IS NULL OR s.status != 'sent')
           AND d.signature_snapshot ->> '$.imageAssetId' IS NOT NULL",
        [account_id.as_str()],
        |row| row.get(0),
    )?;
    needed.extend(current.and_then(|json| {
        EmailSignature::from_stored_json(&json)
            .image_asset_id()
            .map(|asset_id| asset_id.as_str().to_owned())
    }));

    execute(
        transaction,
        "DELETE FROM signature_images
         WHERE account_email = ?1 AND id NOT IN (SELECT value FROM json_each(?2))",
        params![account_id.as_str(), to_json(&needed)],
    )
    .map(drop)
}
