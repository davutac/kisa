//! Conversations that match a search.

use kisa_contracts::{
    EpochMs, SearchField, SearchFilter, SearchRequest, SearchResults, ThreadSummary, fallback,
};
use kisa_db::{Db, StoreError};
use kisa_text::search_match::{to_contains_pattern, to_fts_match_query};
use rusqlite::{Connection, OptionalExtension, params};

use super::{Bindings, IN_ACCOUNTS, clamp_limit};
use crate::reads::{SUMMARY_COLUMNS, read_summary};
use crate::sql::query_all;

const DEFAULT_LIMIT: usize = 50;
const MAX_LIMIT: usize = 200;

/// A word typed one letter at a time matches a large part of a full mailbox before it means
/// anything. This many messages are ranked: the best scoring ones for words, the newest for
/// filters alone.
const MAX_MATCHED_MESSAGES: usize = 5_000;

/// Lower is better. The weights are for `mail_messages_fts`'s columns in order: subject, sender,
/// body. A word in the subject or sender says far more about a message than the same word in a
/// quoted reply, so the body only separates messages that tie on them.
const SCORE: &str = "bm25(mail_messages_fts, 10, 6, 1)";

/// How much age can cost a conversation, and the age that costs half of it. For one word nearly
/// every subject match scores within 0.1 of the best, so relevance alone leaves the order to
/// chance and shows mail from six months ago above this week's. A match in the body only scores
/// about 3 worse than one in the subject: relevance decides what matters, and age decides ties.
const RECENCY_PENALTY: u32 = 4;
const RECENCY_SPAN_MS: EpochMs = 90 * 86_400_000;

const IS_STARRED: &str = "EXISTS (
  SELECT 1 FROM json_each(t.label_ids) AS thread_label WHERE thread_label.value = 'STARRED'
)";
const OUTSIDE_SPAM_AND_TRASH: &str = "t.is_in_spam = 0 AND t.is_in_trash = 0";

/// Conversations matching every word and filter, in Spam only when the search names it. Words are
/// a question of relevance, answered by rank against a mild penalty for age as of `now`; filters
/// alone are a question about a mailbox, answered by date.
pub async fn search_threads(
    db: &Db,
    request: SearchRequest,
    now: EpochMs,
) -> Result<SearchResults, StoreError> {
    if request.account_ids.is_empty() {
        return Ok(SearchResults::default());
    }

    db.read(fallback::SEARCH_MAIL, move |connection| {
        search(connection, &request, now)
    })
    .await
}

fn search(
    connection: &Connection,
    request: &SearchRequest,
    now: EpochMs,
) -> rusqlite::Result<SearchResults> {
    let limit = clamp_limit(request.limit, DEFAULT_LIMIT, MAX_LIMIT);
    let (sql, bindings) = search_query(request, now, limit);
    let mut matches: Vec<(String, String)> = query_all(
        connection,
        &sql,
        rusqlite::params_from_iter(bindings.0),
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let has_more = matches.len() > limit;
    matches.truncate(limit);

    Ok(SearchResults {
        has_more,
        threads: load_rows(connection, &matches)?,
    })
}

/// The rows of the matched conversations, in the order of the matches. Sorting whole rows, with
/// their attachments and labels, would cost more than looking up the few that are shown.
fn load_rows(
    connection: &Connection,
    matches: &[(String, String)],
) -> rusqlite::Result<Vec<ThreadSummary>> {
    let mut statement = connection.prepare_cached(&format!(
        "SELECT {SUMMARY_COLUMNS} FROM mail_threads t WHERE t.account_id = ?1 AND t.thread_id = ?2"
    ))?;
    let mut threads = Vec::with_capacity(matches.len());

    for (account_id, thread_id) in matches {
        threads.extend(
            statement
                .query_row(params![account_id, thread_id], read_summary)
                .optional()?,
        );
    }

    Ok(threads)
}

fn search_query(request: &SearchRequest, now: EpochMs, limit: usize) -> (String, Bindings) {
    let mut bindings = Bindings::new(&request.account_ids);
    let searches_spam = request
        .filters
        .iter()
        .any(|filter| filter.field == SearchField::Label && filter.value.to_lowercase() == "spam");
    let words = to_fts_match_query(request.text.as_deref().unwrap_or_default())
        .map(|query| bindings.add(query));
    let mut in_message: Vec<String> = request
        .filters
        .iter()
        .filter_map(|filter| message_condition(filter, &mut bindings))
        .collect();
    for (comparison, bound) in [
        (">=", request.received_from),
        ("<", request.received_before),
    ] {
        if let Some(at) = bound {
            in_message.push(format!("m.received_at {comparison} {}", bindings.add(at)));
        }
    }
    let mut in_thread: Vec<String> = request
        .filters
        .iter()
        .filter_map(|filter| thread_condition(filter, &mut bindings))
        .collect();
    let matches_messages = words.is_some() || !in_message.is_empty();

    let left_out: Vec<&str> = [
        (!searches_spam, "is_in_spam"),
        (request.except_trash, "is_in_trash"),
    ]
    .into_iter()
    .filter_map(|(is_left_out, place)| is_left_out.then_some(place))
    .collect();
    in_thread.extend(left_out.iter().map(|place| format!("t.{place} = 0")));
    if !left_out.is_empty() {
        // Before the scan is capped, or a mailbox full of spam would use up the cap. The
        // plus signs keep SQLite from the indexes of these columns: nearly every conversation is in
        // them, and it would go through them all for each message.
        let places: String = left_out
            .iter()
            .map(|place| format!(" AND +message_thread.{place} = 0"))
            .collect();
        in_message.push(format!(
            "EXISTS (
               SELECT 1 FROM mail_threads message_thread
               WHERE message_thread.account_id = m.account_id
                 AND message_thread.thread_id = m.thread_id{places}
             )"
        ));
    }

    in_message.push(format!("m.account_id {IN_ACCOUNTS}"));
    in_thread.push(format!("t.account_id {IN_ACCOUNTS}"));

    let matched = if matches_messages {
        matched_threads(words.as_deref(), &in_message.join(" AND "))
    } else {
        String::new()
    };
    let from = if matches_messages {
        // From the matches to their rows: left to choose, SQLite reads every conversation in the
        // mailbox and looks each up in the matches.
        "matched CROSS JOIN mail_threads t
           ON matched.account_id = t.account_id AND matched.thread_id = t.thread_id"
    } else {
        "mail_threads t"
    };
    let relevance = if words.is_some() {
        let now = bindings.add(now);

        format!(
            "matched.score + {RECENCY_PENALTY} * (
               1.0 - 1.0 / (1.0 + max(0, {now} - t.latest_at) * 1.0 / {RECENCY_SPAN_MS})
             ) ASC, "
        )
    } else {
        String::new()
    };

    let sql = format!(
        "{matched}
         SELECT t.account_id, t.thread_id FROM {from}
         WHERE {}
         ORDER BY {relevance}t.latest_at DESC, t.account_id ASC, t.thread_id ASC
         LIMIT {}",
        in_thread.join(" AND "),
        limit + 1
    );

    (sql, bindings)
}

/// The conversations with a matching message, scored by their best one, so that a long
/// conversation does not suffer for its messages that say nothing of the query.
///
/// The sets are materialized on purpose: SQLite is otherwise free to run the full-text query once
/// for every conversation it considers. The words' matches are sorted before anything is looked up
/// about them, so that only as many messages are read as the cap needs, not all that match. The
/// limit of -1 is no limit, but without one SQLite may drop the order of a subquery.
fn matched_threads(words: Option<&str>, conditions: &str) -> String {
    let (hits, score, source, order) = match words {
        Some(words) => (
            format!(
                "hits AS MATERIALIZED (
                   SELECT rowid AS message, {SCORE} AS score FROM mail_messages_fts
                   WHERE mail_messages_fts MATCH {words}
                   ORDER BY score LIMIT -1
                 ), "
            ),
            "hits.score",
            "hits CROSS JOIN mail_messages m ON m.rowid = hits.message",
            "",
        ),
        None => (
            String::new(),
            "0",
            "mail_messages m",
            "ORDER BY m.received_at DESC",
        ),
    };

    format!(
        "WITH {hits}matched AS MATERIALIZED (
           SELECT account_id, thread_id, min(score) AS score FROM (
             SELECT m.account_id, m.thread_id, {score} AS score
             FROM {source}
             WHERE {conditions}
             {order}
             LIMIT {MAX_MATCHED_MESSAGES}
           )
           GROUP BY account_id, thread_id
         )"
    )
}

/// A filter on messages. A conversation matches when any one of its messages does, which is how
/// `from:` finds one the sender only replied to.
fn message_condition(filter: &SearchFilter, bindings: &mut Bindings) -> Option<String> {
    let mut pattern = || bindings.add(to_contains_pattern(&filter.value));

    match filter.field {
        SearchField::From => {
            let pattern = pattern();

            Some(format!(
                r"(m.from_address LIKE {pattern} ESCAPE '\'
                   OR coalesce(m.from_name, '') LIKE {pattern} ESCAPE '\')"
            ))
        }
        SearchField::To => Some(format!(
            r"EXISTS (
                SELECT 1 FROM json_each(m.to_addresses) AS recipient
                WHERE recipient.value LIKE {} ESCAPE '\'
              )",
            pattern()
        )),
        SearchField::Subject => Some(format!(r"m.subject LIKE {} ESCAPE '\'", pattern())),
        // Days come as the request's own bounds.
        SearchField::After
        | SearchField::Before
        | SearchField::Has
        | SearchField::Is
        | SearchField::Label => None,
    }
}

/// A filter the conversation's own row answers. An unknown value of `is:` or `has:` is ignored.
fn thread_condition(filter: &SearchFilter, bindings: &mut Bindings) -> Option<String> {
    let value = filter.value.to_lowercase();

    match (filter.field, &*value) {
        (SearchField::Is, "unread") => Some("t.is_unread = 1".to_owned()),
        (SearchField::Is, "read") => Some("t.is_unread = 0".to_owned()),
        (SearchField::Is, "starred") => Some(IS_STARRED.to_owned()),
        (SearchField::Label, "inbox") => Some("t.is_in_inbox = 1".to_owned()),
        (SearchField::Label, "spam") => Some("t.is_in_spam = 1".to_owned()),
        (SearchField::Label, "trash") => Some("t.is_in_trash = 1".to_owned()),
        (SearchField::Label, "sent") => {
            Some(format!("t.is_in_sent = 1 AND {OUTSIDE_SPAM_AND_TRASH}"))
        }
        // As the Starred place lists it, so a label named "starred" is not it.
        (SearchField::Label, "starred") => {
            Some(format!("{IS_STARRED} AND {OUTSIDE_SPAM_AND_TRASH}"))
        }
        (SearchField::Label, _) => {
            let label = bindings.add(filter.value.clone());

            Some(format!(
                "EXISTS (
                   SELECT 1 FROM json_each(t.label_ids) AS thread_label
                   WHERE lower(thread_label.value) IN (lower({label}), lower('u:' || {label}))
                 )"
            ))
        }
        (SearchField::Has, value) if value.starts_with("attach") => {
            Some("t.has_attachments = 1".to_owned())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use kisa_contracts::AccountId;

    use super::*;
    use crate::reads::plans::{database, plan, reads_whole_mailbox};

    fn steps(text: &str, filters: Vec<SearchFilter>) -> Vec<String> {
        let request = SearchRequest {
            account_ids: vec![AccountId::new("one@example.com").expect("an id")],
            filters,
            text: Some(text.to_owned()),
            ..SearchRequest::default()
        };
        let (sql, bindings) = search_query(&request, 0, DEFAULT_LIMIT);

        plan(&database(), &sql, rusqlite::params_from_iter(bindings.0))
    }

    #[test]
    fn words_read_only_the_conversations_they_match() {
        let steps = steps("subject", Vec::new());

        assert!(steps.iter().any(|step| step == "SCAN matched"), "{steps:?}");
        assert!(
            !steps.iter().any(|step| reads_whole_mailbox(step)),
            "{steps:?}"
        );
    }

    #[test]
    fn a_sender_is_matched_without_reading_messages() {
        let steps = steps(
            "",
            vec![SearchFilter {
                field: SearchField::From,
                value: "example".to_owned(),
            }],
        );

        assert!(
            steps
                .iter()
                .any(|step| step.contains("COVERING INDEX mail_messages_from_idx")),
            "{steps:?}"
        );
    }

    #[test]
    fn leaving_out_trash_looks_up_only_the_conversation_of_a_message() {
        let request = SearchRequest {
            account_ids: vec![AccountId::new("one@example.com").expect("an id")],
            except_trash: true,
            filters: vec![SearchFilter {
                field: SearchField::To,
                value: "example".to_owned(),
            }],
            ..SearchRequest::default()
        };
        let (sql, bindings) = search_query(&request, 0, DEFAULT_LIMIT);
        let steps = plan(&database(), &sql, rusqlite::params_from_iter(bindings.0));

        assert!(
            !steps
                .iter()
                .any(|step| step.contains("message_thread") && step.contains("trash_idx")),
            "{steps:?}"
        );
    }
}
