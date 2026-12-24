//! Unread counts.

use kisa_contracts::{
    AccountCount, AccountId, LabelCount, LabelId, UnreadCounts, UnreadLabels, fallback,
};
use kisa_db::{Db, StoreError};
use kisa_mail::ids::user_label_path;

use crate::sql::{Id, query_all, to_json};

/// Unread conversations outside Spam and Trash. `mail_threads_unread_idx` holds only these, and
/// SQLite can use it only for a query that states its conditions as literals. It is named because,
/// left to choose, SQLite walks every conversation outside Trash.
macro_rules! unread_threads {
    () => {
        "mail_threads t INDEXED BY mail_threads_unread_idx
         WHERE t.is_unread = 1 AND t.is_in_spam = 0 AND t.is_in_trash = 0"
    };
}

const UNREAD_COUNTS: &str = concat!(
    "SELECT
       (SELECT count(*) FROM ",
    unread_threads!(),
    "    AND t.is_in_inbox = 1
          AND t.account_id IN (SELECT value FROM json_each(?1))),
       (SELECT count(*) FROM mail_threads INDEXED BY mail_threads_spam_idx
        WHERE is_in_spam = 1
          AND is_unread = 1
          AND account_id IN (SELECT value FROM json_each(?1)))"
);

/// Only connected accounts count, so what a disconnected one left behind never does.
const UNREAD_BADGE: &str = concat!(
    "SELECT count(*) FROM ",
    unread_threads!(),
    " AND t.is_in_inbox = 1
      AND t.account_id IN (SELECT account_id FROM mail_accounts)"
);

const UNREAD_BY_LABEL: &str = concat!(
    "SELECT unread.account_id, thread_label.value, count(DISTINCT unread.thread_id)
     FROM (SELECT t.account_id, t.thread_id, t.label_ids FROM ",
    unread_threads!(),
    "        AND t.account_id IN (SELECT value FROM json_each(?1))) AS unread
     JOIN json_each(unread.label_ids) AS thread_label
     WHERE thread_label.type = 'text'
     GROUP BY unread.account_id, thread_label.value"
);

const UNREAD_BY_ACCOUNT: &str = concat!(
    "SELECT t.account_id, count(*) FROM ",
    unread_threads!(),
    " AND t.account_id IN (SELECT value FROM json_each(?1))
      AND EXISTS (
        SELECT 1 FROM json_each(t.label_ids) AS thread_label
        WHERE thread_label.type = 'text'
          AND substr(thread_label.value, 1, 2) = 'u:'
          AND length(thread_label.value) > 2
      )
     GROUP BY t.account_id"
);

/// Unread conversations in the accounts' Inbox, as the Unread filter lists it, and in their Spam,
/// which the server's own retention keeps small.
pub async fn read_unread_counts(
    db: &Db,
    account_ids: &[AccountId],
) -> Result<UnreadCounts, StoreError> {
    if account_ids.is_empty() {
        return Ok(UnreadCounts::default());
    }

    let accounts = to_json(account_ids);

    db.read(fallback::UNREAD_COUNTS, move |connection| {
        connection
            .prepare_cached(UNREAD_COUNTS)?
            .query_row([accounts], |row| {
                Ok(UnreadCounts {
                    inbox: row.get(0)?,
                    spam: row.get(1)?,
                })
            })
    })
    .await
}

/// Unread Inbox conversations in every connected account, for the Dock badge.
pub async fn read_unread_badge_count(db: &Db) -> Result<u32, StoreError> {
    db.read("Could not read the unread email count", |connection| {
        connection
            .prepare_cached(UNREAD_BADGE)?
            .query_row([], |row| row.get(0))
    })
    .await
}

/// Unread conversations on each user label's place: outside Spam and Trash, whether or not in the
/// Inbox. Labels keep the case the conversation carries; the UI folds them as the catalog does.
/// Each account's total counts a conversation once however many labels it carries, for the row that
/// stands for them all.
pub async fn read_unread_labels(
    db: &Db,
    account_ids: &[AccountId],
) -> Result<UnreadLabels, StoreError> {
    if account_ids.is_empty() {
        return Ok(UnreadLabels::default());
    }

    let accounts = to_json(account_ids);

    db.read(fallback::UNREAD_LABELS, move |connection| {
        let labels = query_all(connection, UNREAD_BY_LABEL, [&accounts], |row| {
            let Id(account_id) = row.get(0)?;
            let Id(label_id): Id<LabelId> = row.get(1)?;
            let count = row.get(2)?;

            Ok(user_label_path(label_id.as_str())
                .filter(|label| !label.is_empty())
                .map(|label| LabelCount {
                    account_id,
                    count,
                    label: label.to_owned(),
                }))
        })?;
        let accounts = query_all(connection, UNREAD_BY_ACCOUNT, [&accounts], |row| {
            let Id(account_id) = row.get(0)?;

            Ok(AccountCount {
                account_id,
                count: row.get(1)?,
            })
        })?;

        Ok(UnreadLabels {
            accounts,
            labels: labels.into_iter().flatten().collect(),
        })
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::super::plans::{database, plan};
    use super::*;

    #[test]
    fn unread_mail_is_counted_from_the_unread_index() {
        let connection = database();
        let accounts = to_json(&["one@example.com"]);

        for (sql, params) in [
            (UNREAD_COUNTS, &[&accounts][..]),
            (UNREAD_BY_LABEL, &[&accounts]),
            (UNREAD_BY_ACCOUNT, &[&accounts]),
            (UNREAD_BADGE, &[]),
        ] {
            let steps = plan(&connection, sql, rusqlite::params_from_iter(params));

            assert!(
                steps
                    .iter()
                    .any(|step| step.contains("INDEX mail_threads_unread_idx")),
                "{steps:?}"
            );
        }
    }
}
