//! Addresses offered for `from:` and `to:`.

use kisa_contracts::{AddressRole, SenderSuggestion, SenderSuggestionRequest, fallback};
use kisa_db::{Db, StoreError};
use kisa_text::search_match::to_contains_pattern;
use kisa_text::whitespace::trim;

use super::{Bindings, IN_ACCOUNTS, clamp_limit};
use crate::sql::query_all;

const DEFAULT_LIMIT: usize = 8;
const MAX_LIMIT: usize = 50;

pub(crate) fn clamp_sender_limit(limit: Option<u32>) -> usize {
    clamp_limit(limit, DEFAULT_LIMIT, MAX_LIMIT)
}

/// The addresses that wrote to these accounts, or that they wrote to, most mail first. The role
/// for composing is [`CorrespondentCache`](crate::correspondents::CorrespondentCache)'s, so it
/// gets nothing here.
pub async fn suggest_senders(
    db: &Db,
    request: SenderSuggestionRequest,
) -> Result<Vec<SenderSuggestion>, StoreError> {
    let Some((sql, bindings)) = suggestion_query(&request) else {
        return Ok(Vec::new());
    };

    db.read(fallback::LIST_SENDERS, move |connection| {
        query_all(
            connection,
            &sql,
            rusqlite::params_from_iter(bindings.0),
            |row| {
                let name: String = row.get(1)?;

                Ok(SenderSuggestion {
                    address: row.get(0)?,
                    message_count: row.get(2)?,
                    name: (!name.is_empty()).then_some(name),
                })
            },
        )
    })
    .await
}

fn suggestion_query(request: &SenderSuggestionRequest) -> Option<(String, Bindings)> {
    if request.account_ids.is_empty() {
        return None;
    }

    let mut bindings = Bindings::new(&request.account_ids);
    let query = trim(request.query.as_deref().unwrap_or_default());
    let pattern = (!query.is_empty()).then(|| bindings.add(to_contains_pattern(query)));
    let limit = clamp_sender_limit(request.limit);

    let sql = match request.role {
        Some(AddressRole::Correspondent) => return None,
        // Recipients come from the accounts' own mail only. `to_addresses` has no index, so the
        // scan is narrowed by one that exists, to the messages these accounts wrote, which is a
        // small part of a mailbox and exactly what `to:` asks about.
        Some(AddressRole::Recipient) => {
            let matching = pattern.map_or_else(String::new, |pattern| {
                format!(r" AND recipient.value LIKE {pattern} ESCAPE '\'")
            });

            format!(
                "SELECT recipient.value AS address, '' AS name, count(*) AS message_count
                 FROM mail_messages m
                 JOIN json_each(m.to_addresses) AS recipient
                 WHERE m.account_id {IN_ACCOUNTS} AND m.from_address {IN_ACCOUNTS}{matching}
                 GROUP BY lower(recipient.value)
                 ORDER BY message_count DESC, address ASC
                 LIMIT {limit}"
            )
        }
        Some(AddressRole::Sender) | None => {
            let matching = pattern.map_or_else(String::new, |pattern| {
                format!(
                    r" AND (m.from_address LIKE {pattern} ESCAPE '\'
                        OR coalesce(m.from_name, '') LIKE {pattern} ESCAPE '\')"
                )
            });

            format!(
                "SELECT m.from_address AS address, max(coalesce(m.from_name, '')) AS name,
                        count(*) AS message_count
                 FROM mail_messages m
                 WHERE m.account_id {IN_ACCOUNTS}{matching}
                 GROUP BY lower(m.from_address)
                 ORDER BY message_count DESC, address ASC
                 LIMIT {limit}"
            )
        }
    };

    Some((sql, bindings))
}
