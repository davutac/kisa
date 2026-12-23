//! The senders an account's user lets load remote images. Whether trust applies to a message at all
//! is [`can_apply_sender_trust`](kisa_shared::sender_trust::can_apply_sender_trust).

use std::collections::HashSet;

use kisa_contracts::{AccountId, TrustedImageSender, fallback};
use kisa_db::{Db, Lane, StoreError};
use kisa_text::whitespace::trim;
use rusqlite::{Connection, params};

use crate::sql::{Id, execute, query_all};

/// One account's trusted senders, to check each message of a conversation after one read.
pub struct TrustedImageSenders(HashSet<String>);

impl TrustedImageSenders {
    pub fn contains(&self, sender_email: &str) -> bool {
        self.0.contains(&normalize(sender_email))
    }
}

/// Every account's trusted senders, oldest first.
pub async fn list_trusted_image_senders(db: &Db) -> Result<Vec<TrustedImageSender>, StoreError> {
    db.read(fallback::LIST_TRUSTED_IMAGE_SENDERS, all).await
}

pub async fn load_trusted_image_senders(
    db: &Db,
    account_id: &AccountId,
) -> Result<TrustedImageSenders, StoreError> {
    let account_email = normalize(account_id.as_str());

    db.read(fallback::LIST_TRUSTED_IMAGE_SENDERS, move |connection| {
        connection
            .prepare_cached(
                "SELECT sender_email FROM mail_trusted_image_senders WHERE account_email = ?1",
            )?
            .query_map([account_email], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()
            .map(TrustedImageSenders)
    })
    .await
}

/// Trusts a sender for one account, and gives every account's trusted senders as they are now.
pub async fn trust_image_sender(
    db: &Db,
    sender: &TrustedImageSender,
) -> Result<Vec<TrustedImageSender>, StoreError> {
    let account_email = normalize(sender.account_id.as_str());
    let sender_email = normalize(&sender.sender_email);

    db.write(
        Lane::Foreground,
        fallback::TRUST_IMAGE_SENDER,
        move |transaction, now| {
            execute(
                transaction,
                "INSERT INTO mail_trusted_image_senders (account_email, created_at, sender_email)
                 VALUES (?1, ?2, ?3) ON CONFLICT DO NOTHING",
                params![account_email, now, sender_email],
            )?;

            all(transaction)
        },
    )
    .await
}

/// Forgets what a disconnected account trusted.
pub async fn forget_trusted_image_senders(
    db: &Db,
    account_id: &AccountId,
) -> Result<(), StoreError> {
    let account_email = normalize(account_id.as_str());

    db.write(
        Lane::Foreground,
        "Could not delete the senders you trust with images",
        move |transaction, _| {
            execute(
                transaction,
                "DELETE FROM mail_trusted_image_senders WHERE account_email = ?1",
                [account_email],
            )
            .map(drop)
        },
    )
    .await
}

fn all(connection: &Connection) -> rusqlite::Result<Vec<TrustedImageSender>> {
    query_all(
        connection,
        "SELECT account_email, sender_email FROM mail_trusted_image_senders ORDER BY rowid",
        [],
        |row| {
            let Id(account_id) = row.get(0)?;

            Ok(TrustedImageSender {
                account_id,
                sender_email: row.get(1)?,
            })
        },
    )
}

/// Addresses come from headers and from the UI, so both need one spelling to be compared.
fn normalize(address: &str) -> String {
    trim(address).to_lowercase()
}
