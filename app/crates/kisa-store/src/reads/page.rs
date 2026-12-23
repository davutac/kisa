//! One page of a mailbox or label.

use kisa_contracts::{
    Mailbox, MailboxPlace, ThreadCursor, ThreadPage, ThreadPageRequest, ThreadSummary, fallback,
};
use kisa_db::{Db, StoreError};
use kisa_mail::ids::user_label_id;
use rusqlite::Connection;

use super::summary::{SUMMARY_COLUMNS, read_summary};
use crate::search::{Bindings, IN_ACCOUNTS};
use crate::sql::query_all;

pub const THREAD_PAGE_SIZE: usize = 50;

/// One page, newest first, starting after the request's cursor. Every condition is in SQL, so a
/// sparse label cannot give short pages while the cursor walks past conversations it leaves out.
pub async fn read_thread_page(
    db: &Db,
    request: ThreadPageRequest,
) -> Result<ThreadPage, StoreError> {
    if request.account_ids.is_empty() {
        return Ok(ThreadPage::default());
    }

    db.read(fallback::LIST_CACHED_THREAD_PAGE, move |connection| {
        thread_page(connection, &request)
    })
    .await
}

fn thread_page(
    connection: &Connection,
    request: &ThreadPageRequest,
) -> rusqlite::Result<ThreadPage> {
    let (sql, bindings) = page_query(request);
    let mut threads = query_all(
        connection,
        &sql,
        rusqlite::params_from_iter(bindings.0),
        read_summary,
    )?;
    let has_more = threads.len() > THREAD_PAGE_SIZE;
    threads.truncate(THREAD_PAGE_SIZE);

    Ok(ThreadPage {
        next_cursor: threads.last().filter(|_| has_more).map(cursor_after),
        threads,
    })
}

fn cursor_after(thread: &ThreadSummary) -> ThreadCursor {
    ThreadCursor {
        account_id: thread.account_id.clone(),
        latest_at: thread.latest_at,
        thread_id: thread.thread_id.clone(),
    }
}

/// The index a place's rows are walked in, in page order, and the condition that lists them:
/// [`listing_places`](kisa_shared::places::listing_places) stated in SQL. `tests/read_side/places.rs`
/// holds the two together.
///
/// The index is named because SQLite, planning without statistics, takes the Trash one for all of
/// them, and then a nearly empty Inbox reads the whole archive to fill a page.
fn listed_in(place: &MailboxPlace, bindings: &mut Bindings) -> (&'static str, String) {
    let (index, condition) = match place {
        MailboxPlace::System(Mailbox::Inbox) => (
            "mail_threads_inbox_idx",
            "t.is_in_inbox = 1 AND t.is_in_spam = 0 AND t.is_in_trash = 0",
        ),
        MailboxPlace::System(Mailbox::Sent) => (
            "mail_threads_sent_idx",
            "t.is_in_sent = 1 AND t.is_in_spam = 0 AND t.is_in_trash = 0",
        ),
        MailboxPlace::System(Mailbox::Spam) => ("mail_threads_spam_idx", "t.is_in_spam = 1"),
        MailboxPlace::System(Mailbox::Trash) => ("mail_threads_trash_idx", "t.is_in_trash = 1"),
        MailboxPlace::System(Mailbox::Starred) => (
            "mail_threads_trash_idx",
            "t.is_in_trash = 0 AND t.is_in_spam = 0 AND EXISTS (
               SELECT 1 FROM json_each(t.label_ids) AS thread_label
               WHERE thread_label.value = 'STARRED'
             )",
        ),
        // `lower` folds ASCII on both sides, so a label with other capitals still matches itself.
        MailboxPlace::Label(label) => {
            let label_id = bindings.add(String::from(user_label_id(label)));

            return (
                "mail_threads_trash_idx",
                format!(
                    "t.is_in_trash = 0 AND t.is_in_spam = 0 AND EXISTS (
                       SELECT 1 FROM json_each(t.label_ids) AS thread_label
                       WHERE lower(thread_label.value) = lower({label_id})
                     )"
                ),
            );
        }
    };

    (index, condition.to_owned())
}

fn page_query(request: &ThreadPageRequest) -> (String, Bindings) {
    const INBOX: MailboxPlace = MailboxPlace::System(Mailbox::Inbox);

    let mut bindings = Bindings::new(&request.account_ids);
    let place = request.mailbox.as_ref().unwrap_or(&INBOX);
    let (index, listed) = listed_in(place, &mut bindings);
    let unread = if request.unread_only {
        " AND t.is_unread = 1"
    } else {
        ""
    };
    let after = request.cursor.as_ref().map_or_else(String::new, |cursor| {
        let latest_at = bindings.add(cursor.latest_at);
        let account_id = bindings.add(cursor.account_id.as_str().to_owned());
        let thread_id = bindings.add(cursor.thread_id.as_str().to_owned());

        // The first bound says nothing the rest does not, but only it can start the index walk
        // at the cursor, so a page far down costs what the first one does.
        format!(
            " AND t.latest_at <= {latest_at} AND (
                t.latest_at < {latest_at}
                OR (t.latest_at = {latest_at} AND t.account_id > {account_id})
                OR (t.latest_at = {latest_at} AND t.account_id = {account_id}
                  AND t.thread_id > {thread_id})
              )"
        )
    });
    let sql = format!(
        "SELECT {SUMMARY_COLUMNS}
         FROM mail_threads t INDEXED BY {index}
         WHERE t.account_id {IN_ACCOUNTS} AND {listed}{unread}{after}
         ORDER BY t.latest_at DESC, t.account_id ASC, t.thread_id ASC
         LIMIT {}",
        THREAD_PAGE_SIZE + 1
    );

    (sql, bindings)
}

#[cfg(test)]
mod tests {
    use kisa_contracts::{AccountId, ThreadId};

    use super::super::plans::{database, plan};
    use super::*;

    #[test]
    fn every_page_is_one_walk_of_its_index() {
        let connection = database();
        let account_id = AccountId::new("one@example.com").expect("an id");
        let cursor = ThreadCursor {
            account_id: account_id.clone(),
            latest_at: 1,
            thread_id: ThreadId::new("t").expect("an id"),
        };
        let label = MailboxPlace::Label("Work".to_owned());
        let places = Mailbox::ALL.iter().copied().map(MailboxPlace::System);

        for place in places.chain([label]) {
            for (unread_only, cursor) in [(false, None), (true, None), (false, Some(&cursor))] {
                let is_continued = cursor.is_some();
                let (sql, bindings) = page_query(&ThreadPageRequest {
                    account_ids: vec![account_id.clone()],
                    cursor: cursor.cloned(),
                    mailbox: Some(place.clone()),
                    unread_only,
                });
                let steps = plan(&connection, &sql, rusqlite::params_from_iter(bindings.0));

                assert!(steps[0].starts_with("SEARCH t USING INDEX"), "{steps:?}");
                assert_eq!(steps[0].contains("latest_at<?"), is_continued, "{steps:?}");
                // Sorting would mean reading every row of the place first.
                assert!(
                    !steps.iter().any(|step| step.contains("TEMP B-TREE")),
                    "{steps:?}"
                );
            }
        }
    }
}
