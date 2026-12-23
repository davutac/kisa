//! Reusable full-composer presets.

use std::sync::Arc;

use kisa_contracts::{
    EventSink, HtmlAndText, KisaEvent, Reply, Template, TemplateChange, TemplateId, TemplateInput,
    fallback,
};
use kisa_db::rusqlite::{Connection, OptionalExtension, Row, params};
use kisa_db::{Db, Lane, rusqlite};
use kisa_shared::template::validate_template_text;
use kisa_store::sql::{Id, Json, execute, query_all};
use kisa_text::whitespace::trim;

use crate::store_failure;

const COLUMNS: &str = "account_email, bcc, body_html, body_text, cc, created_at, id, name, subject,
   \"to\", updated_at";

pub struct TemplateService {
    db: Db,
    events: Arc<dyn EventSink>,
}

impl TemplateService {
    pub fn new(db: Db, events: Arc<dyn EventSink>) -> Self {
        Self { db, events }
    }

    /// By name.
    pub async fn list(&self) -> Reply<Vec<Template>> {
        self.db
            .read(fallback::LIST_TEMPLATES, |connection| {
                query_all(
                    connection,
                    &format!("SELECT {COLUMNS} FROM composer_templates ORDER BY name, id"),
                    [],
                    read,
                )
            })
            .await
            .map_err(store_failure)
    }

    /// Creates the template or replaces the one with its id. A name is used once, whatever its
    /// case.
    pub async fn save(&self, input: TemplateInput) -> Reply<Template> {
        let name = trim(&input.name).to_owned();

        if name.is_empty() {
            return Err("Template name is required".into());
        }

        input.validate().map_err(|_| fallback::SAVE_TEMPLATE)?;

        for text in [&input.subject, &input.body.text] {
            validate_template_text(text)
                .map_err(|error| kisa_contracts::UserError::new(error.to_string()))?;
        }

        let input = TemplateInput { name, ..input };
        let saved = self
            .db
            .write(
                Lane::Foreground,
                fallback::SAVE_TEMPLATE,
                move |transaction, now| {
                    if !can_save(transaction, &input)? {
                        return Ok(None);
                    }

                    execute(
                        transaction,
                        &format!(
                            "INSERT INTO composer_templates ({COLUMNS})
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?6)
                             ON CONFLICT (id) DO UPDATE SET
                               account_email = excluded.account_email, bcc = excluded.bcc,
                               body_html = excluded.body_html, body_text = excluded.body_text,
                               cc = excluded.cc, name = excluded.name,
                               subject = excluded.subject, \"to\" = excluded.\"to\",
                               updated_at = excluded.updated_at"
                        ),
                        params![
                            input.account_id.as_ref().map(|id| id.as_str()),
                            Json(&input.bcc),
                            input.body.html,
                            input.body.text,
                            Json(&input.cc),
                            now,
                            input.id.as_str(),
                            input.name,
                            input.subject,
                            Json(&input.to),
                        ],
                    )?;

                    transaction
                        .prepare_cached(&format!(
                            "SELECT {COLUMNS} FROM composer_templates WHERE id = ?1"
                        ))?
                        .query_row([input.id.as_str()], read)
                        .map(Some)
                },
            )
            .await
            .map_err(store_failure)?
            .ok_or(fallback::SAVE_TEMPLATE)?;

        self.send(TemplateChange::Upsert(saved.clone()));

        Ok(saved)
    }

    /// Deleting one that is gone succeeds.
    pub async fn delete(&self, template_id: TemplateId) -> Reply<()> {
        let id = template_id.clone();
        let removed = self
            .db
            .write(
                Lane::Foreground,
                fallback::DELETE_TEMPLATE,
                move |transaction, _| {
                    execute(
                        transaction,
                        "DELETE FROM composer_templates WHERE id = ?1",
                        [id.as_str()],
                    )
                },
            )
            .await
            .map_err(store_failure)?;

        if removed > 0 {
            self.send(TemplateChange::Remove { template_id });
        }

        Ok(())
    }

    /// Tells the windows every template as it is now. For after an account is disconnected, which
    /// makes its templates usable from any account.
    pub async fn announce_all(&self) -> Reply<()> {
        for template in self.list().await? {
            self.send(TemplateChange::Upsert(template));
        }

        Ok(())
    }

    fn send(&self, change: TemplateChange) {
        self.events.send(KisaEvent::TemplateChanged(change));
    }
}

/// Whether the template's account is connected and no other template has its name.
fn can_save(connection: &Connection, input: &TemplateInput) -> rusqlite::Result<bool> {
    if let Some(account_id) = &input.account_id {
        let connected = connection
            .prepare_cached("SELECT 1 FROM mail_accounts WHERE account_id = ?1")?
            .exists([account_id.as_str()])?;

        if !connected {
            return Ok(false);
        }
    }

    let taken: Option<i64> = connection
        .prepare_cached(
            "SELECT 1 FROM composer_templates WHERE lower(name) = lower(?1) AND id != ?2 LIMIT 1",
        )?
        .query_row([input.name.as_str(), input.id.as_str()], |row| row.get(0))
        .optional()?;

    Ok(taken.is_none())
}

fn read(row: &Row<'_>) -> rusqlite::Result<Template> {
    let account_id: Option<Id<_>> = row.get(0)?;
    let Json(bcc) = row.get(1)?;
    let Json(cc) = row.get(4)?;
    let Id(id) = row.get(6)?;
    let Json(to) = row.get(9)?;

    Ok(Template {
        input: TemplateInput {
            account_id: account_id.map(|Id(id)| id),
            bcc,
            body: HtmlAndText {
                html: row.get(2)?,
                text: row.get(3)?,
            },
            cc,
            id,
            name: row.get(7)?,
            subject: row.get(8)?,
            to,
        },
        created_at: row.get(5)?,
        updated_at: row.get(10)?,
    })
}
