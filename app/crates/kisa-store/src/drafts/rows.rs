//! A draft's row.

use kisa_contracts::{
    AccountId, ContentId, Draft, DraftAttachment, DraftId, DraftInput, DraftKind, EpochMs,
    HtmlAndText, MessageId, SignatureAssetId, SignatureSnapshot, ThreadId, redacted_debug,
};
use rusqlite::types::FromSqlError;
use rusqlite::{Row, Transaction, params};
use serde::Deserialize;

use super::attachments::{StoredDraftAttachment, each};
use crate::sql::{Id, Json, execute};

/// A draft as stored. It becomes a [`Draft`] for one window once its files are authorized there.
#[derive(Clone, PartialEq)]
pub struct StoredDraft {
    pub account_id: Option<AccountId>,
    /// `None` stands for a file whose entry cannot be read. It is shown as unavailable.
    pub attachments: Vec<Option<StoredDraftAttachment>>,
    pub bcc: Vec<String>,
    pub body: HtmlAndText,
    pub cc: Vec<String>,
    pub created_at: EpochMs,
    pub id: DraftId,
    pub kind: DraftKind,
    pub message_id: Option<MessageId>,
    pub signature: Option<SignatureSnapshot>,
    pub signature_removed: bool,
    pub subject: String,
    pub thread_id: Option<ThreadId>,
    pub to: Vec<String>,
    pub updated_at: EpochMs,
}

redacted_debug!(StoredDraft {
    account_id,
    created_at,
    id,
    kind,
    message_id,
    thread_id,
    updated_at
});

impl StoredDraft {
    /// The draft with its attachments as one window may use them.
    pub fn into_draft(self, attachments: Vec<DraftAttachment>) -> Draft {
        Draft {
            created_at: self.created_at,
            updated_at: self.updated_at,
            input: DraftInput {
                account_id: self.account_id,
                attachments,
                bcc: self.bcc,
                body: self.body,
                cc: self.cc,
                id: self.id,
                kind: self.kind,
                message_id: self.message_id,
                signature: self.signature,
                signature_removed: self.signature_removed,
                subject: self.subject,
                thread_id: self.thread_id,
                to: self.to,
            },
        }
    }
}

/// The columns [`read_draft`] takes, of `mail_drafts` aliased `d`. A
/// statement can add its own from column 16 on.
pub(crate) const DRAFT_COLUMNS: &str = r#"d.account_email, d.attachments, d.bcc, d.body_html,
    d.body_text, d.cc, d.created_at, d.id, d.kind, d.message_id, d.signature_snapshot,
    d.signature_removed, d.subject, d.thread_id, d."to", d.updated_at"#;

pub(crate) fn read_draft(row: &Row<'_>) -> rusqlite::Result<StoredDraft> {
    let account_id: Option<Id<AccountId>> = row.get(0)?;
    let Json(bcc) = row.get(2)?;
    let Json(cc) = row.get(5)?;
    let Id(id) = row.get(7)?;
    let message_id: Option<Id<MessageId>> = row.get(9)?;
    let signature: Option<Json<StoredSignature>> = row.get(10)?;
    let thread_id: Option<Id<ThreadId>> = row.get(13)?;
    let Json(to) = row.get(14)?;

    Ok(StoredDraft {
        account_id: account_id.map(|Id(account_id)| account_id),
        attachments: each(row, 1)?,
        bcc,
        body: HtmlAndText {
            html: row.get(3)?,
            text: row.get(4)?,
        },
        cc,
        created_at: row.get(6)?,
        id,
        kind: DraftKind::parse(row.get_ref(8)?.as_str()?).ok_or(FromSqlError::InvalidType)?,
        message_id: message_id.map(|Id(message_id)| message_id),
        signature: signature.map(|Json(signature)| signature.into()),
        signature_removed: row.get(11)?,
        subject: row.get(12)?,
        thread_id: thread_id.map(|Id(thread_id)| thread_id),
        to,
        updated_at: row.get(15)?,
    })
}

/// A signature as stored. Its image is optional to the reader: one whose ids are not valid costs
/// the draft its logo and not the whole draft.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredSignature {
    account_id: AccountId,
    html: String,
    image_asset_id: Option<String>,
    image_content_id: Option<String>,
    text: String,
}

impl From<StoredSignature> for SignatureSnapshot {
    fn from(stored: StoredSignature) -> Self {
        let image = stored
            .image_asset_id
            .and_then(|id| SignatureAssetId::new(id).ok())
            .zip(
                stored
                    .image_content_id
                    .and_then(|id| ContentId::new(id).ok()),
            );
        let (image_asset_id, image_content_id) = image.unzip();

        Self {
            account_id: stored.account_id,
            html: stored.html,
            image_asset_id,
            image_content_id,
            text: stored.text,
        }
    }
}

/// What is written of a draft.
pub(crate) struct DraftRow<'a> {
    pub input: &'a DraftInput,
    pub attachments: &'a [StoredDraftAttachment],
    pub created_at: EpochMs,
    pub updated_at: EpochMs,
}

/// Writes a draft over the row with its id, which keeps its place and creation time.
pub(crate) fn upsert_draft(
    transaction: &Transaction<'_>,
    row: &DraftRow<'_>,
) -> rusqlite::Result<()> {
    let input = row.input;
    let signature = input.signature.clone().map(|mut signature| {
        // One without the other could be neither shown nor sent.
        if signature.image().is_none() {
            signature.image_asset_id = None;
            signature.image_content_id = None;
        }

        Json(signature)
    });

    execute(
        transaction,
        r#"INSERT INTO mail_drafts (
             account_email, attachments, bcc, body_html, body_text, cc, created_at, id, kind,
             message_id, signature_removed, signature_snapshot, subject, thread_id, "to", updated_at
           ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
           ON CONFLICT (id) DO UPDATE SET
             account_email = excluded.account_email,
             attachments = excluded.attachments,
             bcc = excluded.bcc,
             body_html = excluded.body_html,
             body_text = excluded.body_text,
             cc = excluded.cc,
             kind = excluded.kind,
             message_id = excluded.message_id,
             signature_removed = excluded.signature_removed,
             signature_snapshot = excluded.signature_snapshot,
             subject = excluded.subject,
             thread_id = excluded.thread_id,
             "to" = excluded."to",
             updated_at = excluded.updated_at"#,
        params![
            input.account_id.as_ref().map(AccountId::as_str),
            Json(row.attachments),
            Json(&input.bcc),
            input.body.html,
            input.body.text,
            Json(&input.cc),
            row.created_at,
            input.id.as_str(),
            input.kind.as_str(),
            input.message_id.as_ref().map(MessageId::as_str),
            input.signature_removed,
            signature,
            input.subject,
            input.thread_id.as_ref().map(ThreadId::as_str),
            Json(&input.to),
            row.updated_at,
        ],
    )
    .map(drop)
}
