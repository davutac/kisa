//! Images a message's HTML shows with a `cid:` url, kept once fetched so that opening the
//! conversation again needs no server.
//!
//! Which images are fetched at all, and how large they may be, is decided from the HTML before
//! anything reaches this module. Rows leave with their message, with their account, and once unused
//! for longer than the user keeps them.

use std::collections::HashMap;

use kisa_contracts::{EpochMs, redacted_debug};
use kisa_db::{Db, Lane, StoreError};
use kisa_mail::ids::{AccountId, MessageId};
use rusqlite::params;

use crate::projections::unique;
use crate::sql::{Id, execute, query_all, to_json};

pub const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// One image part of one message. Unique only within an account.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct InlineImagePart {
    pub message_id: MessageId,
    /// The IMAP section the image is fetched from.
    pub section: String,
}

#[derive(Clone, PartialEq, Eq)]
pub struct InlineImage {
    pub part: InlineImagePart,
    pub media_type: String,
    pub bytes: Vec<u8>,
}

redacted_debug!(InlineImage { part, media_type });

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptInlineImage {
    pub image: InlineImage,
    /// When it was last shown, kept to the day.
    pub used_at: EpochMs,
}

impl KeptInlineImage {
    /// Whether it was shown long enough ago to record showing it again. Recording at most once a
    /// day keeps opening mail from writing.
    pub fn is_use_stale(&self, now: EpochMs) -> bool {
        self.used_at < now - DAY_MS
    }
}

/// The account's kept images for the given messages.
pub async fn read_inline_images(
    db: &Db,
    account_id: &AccountId,
    message_ids: Vec<MessageId>,
) -> Result<HashMap<InlineImagePart, KeptInlineImage>, StoreError> {
    if message_ids.is_empty() {
        return Ok(HashMap::new());
    }

    let account_id = account_id.clone();

    db.read("Could not read kept inline images", move |connection| {
        let kept = query_all(
            connection,
            "SELECT message_id, section, media_type, data, used_at FROM mail_inline_images
             WHERE account_id = ?1 AND message_id IN (SELECT value FROM json_each(?2))",
            params![account_id.as_str(), to_json(&unique(message_ids))],
            |row| {
                Ok(KeptInlineImage {
                    image: InlineImage {
                        part: InlineImagePart {
                            message_id: row.get::<_, Id<_>>(0)?.0,
                            section: row.get(1)?,
                        },
                        media_type: row.get(2)?,
                        bytes: row.get(3)?,
                    },
                    used_at: row.get(4)?,
                })
            },
        )?;

        Ok(kept
            .into_iter()
            .map(|kept| (kept.image.part.clone(), kept))
            .collect())
    })
    .await
}

/// Keeps fetched images. An image whose message has left the cache while it was being fetched is
/// not kept, so no row outlives its message.
pub async fn save_inline_images(
    db: &Db,
    lane: Lane,
    account_id: &AccountId,
    images: Vec<InlineImage>,
) -> Result<(), StoreError> {
    let account_id = account_id.clone();

    db.write(
        lane,
        "Could not keep inline images",
        move |transaction, now| {
            for InlineImage {
                part,
                media_type,
                bytes,
            } in &images
            {
                execute(
                    transaction,
                    "INSERT OR IGNORE INTO mail_inline_images
                       (account_id, message_id, section, media_type, data, used_at)
                     SELECT ?1, ?2, ?3, ?4, ?5, ?6
                     WHERE EXISTS (
                       SELECT 1 FROM mail_messages WHERE account_id = ?1 AND message_id = ?2
                     )",
                    params![
                        account_id.as_str(),
                        part.message_id.as_str(),
                        part.section,
                        media_type,
                        bytes,
                        now
                    ],
                )?;
            }

            Ok(())
        },
    )
    .await
}

/// Records that the messages' kept images were shown, unless that was recorded within a day.
pub async fn mark_inline_images_used(
    db: &Db,
    lane: Lane,
    account_id: &AccountId,
    message_ids: Vec<MessageId>,
) -> Result<(), StoreError> {
    let account_id = account_id.clone();

    db.write(
        lane,
        "Could not record shown inline images",
        move |transaction, now| {
            execute(
                transaction,
                "UPDATE mail_inline_images SET used_at = ?3
                 WHERE account_id = ?1 AND message_id IN (SELECT value FROM json_each(?2))
                   AND used_at < ?4",
                params![
                    account_id.as_str(),
                    to_json(&unique(message_ids)),
                    now,
                    now - DAY_MS
                ],
            )?;

            Ok(())
        },
    )
    .await
}

/// Removes the account's images not shown since `used_before`.
pub async fn clear_unused_inline_images(
    db: &Db,
    lane: Lane,
    account_id: &AccountId,
    used_before: EpochMs,
) -> Result<(), StoreError> {
    let account_id = account_id.clone();

    db.write(
        lane,
        "Could not clear unused inline images",
        move |transaction, _| {
            execute(
                transaction,
                "DELETE FROM mail_inline_images WHERE account_id = ?1 AND used_at < ?2",
                params![account_id.as_str(), used_before],
            )?;

            Ok(())
        },
    )
    .await
}

/// When an account's unused images were last cleared, and for how many days they were kept then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InlineImageClearing {
    pub at: EpochMs,
    pub retention_days: u32,
}

/// An account's unused images are cleared once a day, and at once when the user shortens or
/// lengthens how long they are kept. Gives the days to keep them when it is time; `None` for
/// `retention_days` keeps them for ever.
pub fn inline_image_clearing_due(
    last: Option<InlineImageClearing>,
    retention_days: Option<u32>,
    now: EpochMs,
) -> Option<u32> {
    retention_days.filter(|days| {
        last.is_none_or(|last| last.retention_days != *days || now - last.at >= DAY_MS)
    })
}
