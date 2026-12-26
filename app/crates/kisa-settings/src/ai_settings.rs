//! The one row of `ai_settings`.

use kisa_contracts::{
    AiProvider, AiProviderModels, AiProviderReasoning, AiSettings, Reply, fallback,
};
use kisa_db::rusqlite::{Connection, OptionalExtension, params};
use kisa_db::{Db, Lane};
use kisa_store::sql::execute;

use crate::store_failure;

const ROW_ID: i64 = 1;

pub async fn load_ai_settings(db: &Db) -> Reply<AiSettings> {
    db.read(fallback::AI_SETTINGS, read)
        .await
        .map_err(store_failure)
}

/// Gives the settings as stored.
pub async fn save_ai_settings(db: &Db, settings: AiSettings) -> Reply<AiSettings> {
    settings
        .validate()
        .map_err(|_| fallback::UPDATE_AI_SETTINGS)?;

    db.write(
        Lane::Foreground,
        fallback::UPDATE_AI_SETTINGS,
        move |transaction, now| {
            execute(
                transaction,
                "INSERT INTO ai_settings (id, active_provider, claude_model, claude_reasoning,
                   cleanup_instructions, codex_model, codex_reasoning, may_read_mailbox,
                   opencode_model, opencode_reasoning, reply_instructions, summary_instructions,
                   updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
                 ON CONFLICT (id) DO UPDATE SET
                   active_provider = excluded.active_provider,
                   claude_model = excluded.claude_model,
                   claude_reasoning = excluded.claude_reasoning,
                   cleanup_instructions = excluded.cleanup_instructions,
                   codex_model = excluded.codex_model,
                   codex_reasoning = excluded.codex_reasoning,
                   may_read_mailbox = excluded.may_read_mailbox,
                   opencode_model = excluded.opencode_model,
                   opencode_reasoning = excluded.opencode_reasoning,
                   reply_instructions = excluded.reply_instructions,
                   summary_instructions = excluded.summary_instructions,
                   updated_at = excluded.updated_at",
                params![
                    ROW_ID,
                    settings.active_provider.map(AiProvider::as_str),
                    settings.provider_models.claude,
                    settings.provider_reasoning.claude,
                    settings.cleanup_user_instructions,
                    settings.provider_models.codex,
                    settings.provider_reasoning.codex,
                    settings.may_read_mailbox,
                    settings.provider_models.opencode,
                    settings.provider_reasoning.opencode,
                    settings.reply_user_instructions,
                    settings.summary_user_instructions,
                    now,
                ],
            )?;

            read(transaction)
        },
    )
    .await
    .map_err(store_failure)
}

fn read(connection: &Connection) -> kisa_db::rusqlite::Result<AiSettings> {
    let stored = connection
        .prepare_cached(
            "SELECT active_provider, claude_model, claude_reasoning, cleanup_instructions,
               codex_model, codex_reasoning, opencode_model, opencode_reasoning,
               reply_instructions, may_read_mailbox, summary_instructions
             FROM ai_settings WHERE id = ?1",
        )?
        .query_row([ROW_ID], |row| {
            let defaults = AiProviderModels::default();
            let or_default =
                |model: String, default| if model.is_empty() { default } else { model };

            Ok(AiSettings {
                // A provider this version does not know counts as none.
                active_provider: row
                    .get::<_, Option<String>>(0)?
                    .and_then(|name| AiProvider::parse(&name)),
                provider_models: AiProviderModels {
                    claude: or_default(row.get(1)?, defaults.claude),
                    codex: or_default(row.get(4)?, defaults.codex),
                    opencode: row.get(6)?,
                },
                provider_reasoning: AiProviderReasoning {
                    claude: row.get(2)?,
                    codex: row.get(5)?,
                    opencode: row.get(7)?,
                },
                cleanup_user_instructions: row.get(3)?,
                may_read_mailbox: row.get(9)?,
                reply_user_instructions: row.get(8)?,
                summary_user_instructions: row.get(10)?,
            })
        })
        .optional()?;

    Ok(stored.unwrap_or_default())
}
