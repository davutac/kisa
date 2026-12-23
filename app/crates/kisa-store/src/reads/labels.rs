//! An account's labels.

use kisa_contracts::{AccountId, Label, LabelBackground, LabelCatalog, LabelKind, fallback};
use kisa_db::{Db, StoreError};
use kisa_shared::label_color::label_color;
use rusqlite::types::FromSqlError;

use super::summary::label_name;
use crate::sql::{Id, query_all};

pub async fn read_label_catalog(
    db: &Db,
    account_id: &AccountId,
) -> Result<LabelCatalog, StoreError> {
    let account_id = account_id.clone();

    db.read(fallback::LIST_LABELS, move |connection| {
        let labels = query_all(
            connection,
            "SELECT label_id, kind, name, background_color FROM mail_labels
             WHERE account_id = ?1
             ORDER BY kind, name",
            [account_id.as_str()],
            |row| {
                let Id(id) = row.get(0)?;
                let kind =
                    LabelKind::parse(row.get_ref(1)?.as_str()?).ok_or(FromSqlError::InvalidType)?;
                let background: Option<String> = row.get(3)?;

                Ok(Label {
                    // One that is not a colour shows as a label without one.
                    color: background
                        .and_then(|background| LabelBackground::new(background).ok())
                        .map(|background| label_color(&background)),
                    name: match kind {
                        LabelKind::System => row.get(2)?,
                        LabelKind::User => label_name(&id),
                    },
                    id,
                    kind,
                    thread_count: None,
                })
            },
        )?;

        Ok(LabelCatalog {
            labels,
            synced_at: None,
        })
    })
    .await
}
