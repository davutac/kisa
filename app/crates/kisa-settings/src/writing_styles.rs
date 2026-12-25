//! The styles AI writes in, with the passages of sent mail that show them.
//!
//! The first few come with the database (see the migration `writing_styles`) and are like any other. An
//! account's passages go with its row, by a foreign key.

use std::sync::Arc;

use kisa_contracts::{
    AccountId, EventSink, KisaEvent, MAX_WRITING_STYLES, Reply, StyleExample, StyleExampleId,
    WritingStyle, WritingStyleId, WritingStyleInput, fallback,
};
use kisa_db::rusqlite::{Connection, params};
use kisa_db::{Db, Lane, rusqlite};
use kisa_store::sql::{Id, execute, query_all};
use kisa_text::whitespace::trim;
use uuid::Uuid;

use crate::store_failure;

const NAME_TAKEN: &str = "Another writing style has this name";
const TOO_MANY: &str = "Delete a writing style before adding another";

pub struct WritingStyleService {
    db: Db,
    events: Arc<dyn EventSink>,
}

/// A style as a model wrote it from sent mail.
pub struct LearnedStyle {
    pub target: StyleTarget,
    pub instructions: String,
    /// Whose mail each passage is from.
    pub examples: Vec<(AccountId, String)>,
}

pub enum StyleTarget {
    /// Takes the place of this one's words, unless the user has changed or deleted it meanwhile.
    Rewrite(WritingStyleId),
    Add {
        name: String,
    },
}

/// In their order.
pub async fn load_writing_styles(db: &Db) -> Reply<Vec<WritingStyle>> {
    db.read(fallback::LIST_WRITING_STYLES, read_all)
        .await
        .map_err(store_failure)
}

impl WritingStyleService {
    pub fn new(db: Db, events: Arc<dyn EventSink>) -> Self {
        Self { db, events }
    }

    pub async fn list(&self) -> Reply<Vec<WritingStyle>> {
        load_writing_styles(&self.db).await
    }

    /// Adds the style or changes the one with its id. It is the user's own from then on.
    pub async fn save(&self, input: WritingStyleInput) -> Reply<WritingStyle> {
        input.validate().map_err(|_| fallback::SAVE_WRITING_STYLE)?;
        let id = input.id.clone();
        let styles = self
            .change(fallback::SAVE_WRITING_STYLE, move |transaction, now| {
                let name = trim(&input.name);
                if is_name_taken(transaction, name, &input.id)? {
                    return Ok(Err(NAME_TAKEN));
                }
                let changed = execute(
                    transaction,
                    "UPDATE writing_styles
                     SET name = ?2, instructions = ?3, is_generic = 0, updated_at = ?4
                     WHERE id = ?1",
                    params![input.id.as_str(), name, trim(&input.instructions), now],
                )?;
                if changed == 0 && !add(transaction, &input.id, name, &input.instructions, now)? {
                    return Ok(Err(TOO_MANY));
                }
                let kept: Vec<i64> = input.kept_examples.iter().map(|id| id.0).collect();
                execute(
                    transaction,
                    "DELETE FROM writing_style_examples
                     WHERE style_id = ?1 AND id NOT IN (SELECT value FROM json_each(?2))",
                    params![input.id.as_str(), kisa_store::sql::Json(kept)],
                )?;
                Ok(Ok(()))
            })
            .await?;

        styles
            .into_iter()
            .find(|style| style.id == id)
            .ok_or_else(|| fallback::SAVE_WRITING_STYLE.into())
    }

    /// Deleting one that is gone succeeds.
    pub async fn delete(&self, style_id: WritingStyleId) -> Reply<()> {
        self.change(fallback::DELETE_WRITING_STYLE, move |transaction, _| {
            execute(
                transaction,
                "DELETE FROM writing_styles WHERE id = ?1",
                [style_id.as_str()],
            )?;
            Ok(Ok(()))
        })
        .await
        .map(|_| ())
    }

    /// Keeps what was learned, all of it or nothing, and answers the styles it is in. A passage whose
    /// account was disconnected meanwhile is left out.
    pub async fn save_learned(&self, learned: Vec<LearnedStyle>) -> Reply<Vec<WritingStyle>> {
        let learned = learned
            .into_iter()
            .map(|style| match &style.target {
                StyleTarget::Rewrite(id) => Ok((id.clone(), style)),
                StyleTarget::Add { .. } => {
                    let id = WritingStyleId::new(Uuid::new_v4().to_string())
                        .map_err(|_| fallback::LEARN_STYLES)?;
                    Ok((id, style))
                }
            })
            .collect::<Reply<Vec<_>>>()?;
        let ids: Vec<_> = learned.iter().map(|(id, _)| id.clone()).collect();
        let styles = self
            .change(fallback::LEARN_STYLES, move |transaction, now| {
                for (id, style) in &learned {
                    let is_kept = match &style.target {
                        StyleTarget::Rewrite(_) => {
                            let changed = execute(
                                transaction,
                                "UPDATE writing_styles
                                 SET instructions = ?2, is_generic = 0, updated_at = ?3
                                 WHERE id = ?1 AND is_generic",
                                params![id.as_str(), style.instructions, now],
                            )?;
                            changed > 0
                        }
                        StyleTarget::Add { name } => {
                            let name = free_name(transaction, name, id)?;
                            if !add(transaction, id, &name, &style.instructions, now)? {
                                return Ok(Err(TOO_MANY));
                            }
                            true
                        }
                    };
                    if !is_kept {
                        continue;
                    }
                    for (account_id, text) in &style.examples {
                        execute(
                            transaction,
                            "INSERT INTO writing_style_examples (style_id, account_id, text)
                             SELECT ?1, account_id, ?3 FROM mail_accounts WHERE account_id = ?2",
                            params![id.as_str(), account_id.as_str(), text],
                        )?;
                    }
                }
                Ok(Ok(()))
            })
            .await?;

        Ok(styles
            .into_iter()
            .filter(|style| ids.contains(&style.id) && !style.is_generic)
            .collect())
    }

    /// Tells the windows the styles as they are now. For after an account is disconnected, which takes
    /// its passages.
    pub async fn announce(&self) -> Reply<()> {
        let styles = self.list().await?;
        self.events.send(KisaEvent::WritingStylesChanged(styles));
        Ok(())
    }

    /// Changes the styles in one transaction, or refuses in words for the user, and tells the windows.
    async fn change(
        &self,
        what: &'static str,
        change: impl FnOnce(&Connection, i64) -> rusqlite::Result<Result<(), &'static str>>
        + Send
        + 'static,
    ) -> Reply<Vec<WritingStyle>> {
        let styles = self
            .db
            .write(Lane::Foreground, what, move |transaction, now| {
                // A refusal comes before anything is written: a style is only ever added alone.
                match change(transaction, now)? {
                    Ok(()) => read_all(transaction).map(Ok),
                    Err(refusal) => Ok(Err(refusal)),
                }
            })
            .await
            .map_err(store_failure)??;
        self.events
            .send(KisaEvent::WritingStylesChanged(styles.clone()));
        Ok(styles)
    }
}

fn is_name_taken(
    connection: &Connection,
    name: &str,
    besides: &WritingStyleId,
) -> rusqlite::Result<bool> {
    // SQLite's `lower` knows only ASCII.
    let names: Vec<String> = query_all(
        connection,
        "SELECT name FROM writing_styles WHERE id != ?1",
        [besides.as_str()],
        |row| row.get(0),
    )?;
    let name = name.to_lowercase();
    Ok(names.iter().any(|other| other.to_lowercase() == name))
}

/// The name, or with a number behind it if another style has it.
fn free_name(
    connection: &Connection,
    name: &str,
    besides: &WritingStyleId,
) -> rusqlite::Result<String> {
    let mut free = name.to_owned();
    let mut number = 1;
    while is_name_taken(connection, &free, besides)? {
        number += 1;
        free = format!("{name} {number}");
    }
    Ok(free)
}

/// `false` if there are as many as there may be.
fn add(
    connection: &Connection,
    id: &WritingStyleId,
    name: &str,
    instructions: &str,
    now: i64,
) -> rusqlite::Result<bool> {
    let most = i64::try_from(MAX_WRITING_STYLES).unwrap_or(i64::MAX);
    let added = execute(
        connection,
        "INSERT INTO writing_styles (id, name, instructions, is_generic, position, updated_at)
         SELECT ?1, ?2, ?3, 0, coalesce(max(position), 0) + 1, ?4 FROM writing_styles
         HAVING count(*) < ?5",
        params![id.as_str(), name, trim(instructions), now, most],
    )?;
    Ok(added > 0)
}

fn read_all(connection: &Connection) -> rusqlite::Result<Vec<WritingStyle>> {
    let mut styles = query_all(
        connection,
        "SELECT id, name, instructions, is_generic FROM writing_styles ORDER BY position, id",
        [],
        |row| {
            let Id(id) = row.get(0)?;
            Ok(WritingStyle {
                id,
                name: row.get(1)?,
                instructions: row.get(2)?,
                examples: Vec::new(),
                is_generic: row.get(3)?,
            })
        },
    )?;
    for style in &mut styles {
        style.examples = query_all(
            connection,
            "SELECT id, account_id, text FROM writing_style_examples WHERE style_id = ?1 ORDER BY id",
            [style.id.as_str()],
            |row| {
                let Id(account_id) = row.get(1)?;
                Ok(StyleExample {
                    id: StyleExampleId(row.get(0)?),
                    account_id,
                    text: row.get(2)?,
                })
            },
        )?;
    }
    Ok(styles)
}
