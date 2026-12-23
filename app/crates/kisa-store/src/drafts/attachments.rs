//! The files a draft attaches, as its row holds them.

use kisa_contracts::{ContentId, redacted_debug};
use rusqlite::Row;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::Value;

use crate::sql::Json;

/// A file the user chose, and what identified it then. A file whose identity has changed since is
/// not sent unasked.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(into = "Stored", try_from = "Stored")]
pub struct StoredDraftAttachment {
    pub birthtime_ms: f64,
    /// Set for an image shown in the text.
    pub content_id: Option<ContentId>,
    pub device: String,
    pub filename: String,
    pub id: String,
    pub inode: String,
    /// Whether the file is Kisa's own copy, deleted with the draft, rather than the user's.
    pub is_app_owned: bool,
    pub media_type: String,
    pub mtime_ms: f64,
    pub path: String,
    pub size: u64,
}

redacted_debug!(StoredDraftAttachment {
    id,
    is_app_owned,
    media_type,
    size
});

/// The JSON of one, its fields in the order the TypeScript app writes them.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stored {
    authorization_version: u8,
    #[serde(serialize_with = "as_javascript_number")]
    birthtime_ms: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    content_id: Option<ContentId>,
    device: String,
    filename: String,
    id: String,
    inode: String,
    media_type: String,
    #[serde(serialize_with = "as_javascript_number")]
    mtime_ms: f64,
    path: String,
    size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    storage: Option<Storage>,
}

#[derive(Serialize, Deserialize)]
enum Storage {
    #[serde(rename = "app-owned")]
    AppOwned,
}

const VERSION: u8 = 1;

/// A stored entry that does not describe a file.
#[derive(Debug, thiserror::Error)]
#[error("not a stored attachment")]
struct Unreadable;

impl From<StoredDraftAttachment> for Stored {
    fn from(attachment: StoredDraftAttachment) -> Self {
        Self {
            authorization_version: VERSION,
            birthtime_ms: attachment.birthtime_ms,
            content_id: attachment.content_id,
            device: attachment.device,
            filename: attachment.filename,
            id: attachment.id,
            inode: attachment.inode,
            media_type: attachment.media_type,
            mtime_ms: attachment.mtime_ms,
            path: attachment.path,
            size: attachment.size,
            storage: attachment.is_app_owned.then_some(Storage::AppOwned),
        }
    }
}

impl TryFrom<Stored> for StoredDraftAttachment {
    type Error = Unreadable;

    fn try_from(stored: Stored) -> Result<Self, Unreadable> {
        let texts = [
            &stored.device,
            &stored.filename,
            &stored.id,
            &stored.inode,
            &stored.path,
        ];
        let is_readable = stored.authorization_version == VERSION
            && stored.birthtime_ms >= 0.0
            && stored.mtime_ms >= 0.0
            && is_media_type(&stored.media_type)
            && texts.into_iter().all(|text| !text.is_empty());

        if !is_readable {
            return Err(Unreadable);
        }

        Ok(Self {
            birthtime_ms: stored.birthtime_ms,
            content_id: stored.content_id,
            device: stored.device,
            filename: stored.filename,
            id: stored.id,
            inode: stored.inode,
            is_app_owned: stored.storage.is_some(),
            media_type: stored.media_type,
            mtime_ms: stored.mtime_ms,
            path: stored.path,
            size: stored.size,
        })
    }
}

/// `type/subtype`, each a run of the characters a media type may have.
fn is_media_type(value: &str) -> bool {
    let is_token = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"!#$&^_.+-".contains(&byte))
    };

    value
        .split_once('/')
        .is_some_and(|(kind, subtype)| is_token(kind) && is_token(subtype))
}

/// Without the `.0` that JavaScript would not write.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "checked to be a whole number a u64 holds"
)]
fn as_javascript_number<S: Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

    if value.fract() == 0.0 && (0.0..=MAX_SAFE_INTEGER).contains(value) {
        serializer.serialize_u64(*value as u64)
    } else {
        serializer.serialize_f64(*value)
    }
}

/// Each stored entry, `None` for one that cannot be read, so that the draft still shows that
/// something was attached there.
pub(super) fn each(
    row: &Row<'_>,
    column: usize,
) -> rusqlite::Result<Vec<Option<StoredDraftAttachment>>> {
    let Json(stored): Json<Value> = row.get(column)?;

    Ok(match stored {
        Value::Array(entries) => entries
            .into_iter()
            .map(|entry| serde_json::from_value(entry).ok())
            .collect(),
        _ => vec![None],
    })
}

/// The entries if all of them can be read, and otherwise none: files are deleted by this answer.
pub(super) fn known(row: &Row<'_>, column: usize) -> rusqlite::Result<Vec<StoredDraftAttachment>> {
    let entries = each(row, column)?;

    Ok(entries
        .into_iter()
        .collect::<Option<_>>()
        .unwrap_or_default())
}
