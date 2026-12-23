//! What each migration keeps, on databases that earlier builds left.

use kisa_db::rusqlite::types::Value;
use kisa_db::rusqlite::{Connection, OptionalExtension, params};
use kisa_db::{MIGRATIONS, MigrateError, Migration, apply_migrations, apply_migrations_from};

use crate::support::{
    TestFile, check_search_index, insert_message, matches, number, open, rows, test_file, texts,
};

const BASELINE: &str = "20261121231100_baseline";
const DROP_OAUTH_COLUMNS: &str = "20261122102513_drop_oauth_columns";
const FLAG_CURSOR: &str = "20261122123610_flag_cursor";
const RESET_GENERIC_BODIES: &str = "20261122205708_reset_generic_bodies";
const MESSAGES: &str = "SELECT rowid, * FROM mail_messages ORDER BY rowid";

fn migrated() -> (Connection, TestFile) {
    let file = test_file();
    let mut connection = open(&file.path);
    apply_migrations(&mut connection).unwrap();

    (connection, file)
}

/// A database an earlier build left, migrated up to and including `last`.
fn left_at(last: &str) -> (Connection, TestFile) {
    let file = test_file();
    let mut connection = open(&file.path);
    apply_migrations_from(&mut connection, through(last)).unwrap();

    (connection, file)
}

fn through(last: &str) -> &'static [Migration] {
    let index = MIGRATIONS
        .iter()
        .position(|migration| migration.name == last)
        .unwrap();

    &MIGRATIONS[..=index]
}

fn just_before(next: &str) -> &'static str {
    let index = MIGRATIONS
        .iter()
        .position(|migration| migration.name == next)
        .unwrap();

    MIGRATIONS[index - 1].name
}

fn text(value: &str) -> Value {
    Value::Text(value.to_owned())
}

#[test]
fn creates_the_mail_tables_and_applying_again_changes_nothing() {
    let (mut connection, _file) = migrated();
    let everything = "SELECT * FROM __drizzle_migrations, sqlite_master";
    let before = rows(&connection, everything);
    apply_migrations(&mut connection).unwrap();

    assert_eq!(rows(&connection, everything), before);
    assert_eq!(
        texts(
            &connection,
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name LIKE 'mail_%'
             AND name NOT LIKE 'mail_messages_fts_%' ORDER BY name"
        ),
        [
            "mail_accounts",
            "mail_body_codes",
            "mail_drafts",
            "mail_inline_images",
            "mail_labels",
            "mail_mailboxes",
            "mail_message_locations",
            "mail_messages",
            "mail_messages_fts",
            "mail_sender_brands",
            "mail_threads",
            "mail_trusted_image_senders",
        ]
    );
}

#[test]
fn a_failing_migration_undoes_the_ones_before_it() {
    let (mut connection, _file) = left_at(BASELINE);
    let before = rows(&connection, "SELECT * FROM sqlite_master");
    let mut migrations = through(FLAG_CURSOR).to_vec();
    migrations.push(Migration {
        name: "20270101000000_broken",
        sql: "CREATE TABLE extra (id INTEGER);\n--> statement-breakpoint\nCREATE TABLE extra (id INTEGER);",
    });

    assert!(apply_migrations_from(&mut connection, &migrations).is_err());

    assert_eq!(rows(&connection, "SELECT * FROM sqlite_master"), before);
    assert_eq!(
        texts(&connection, "SELECT name FROM __drizzle_migrations"),
        [BASELINE]
    );
    apply_migrations(&mut connection).unwrap();
}

#[test]
fn names_the_records_an_earlier_drizzle_left_without_names() {
    let (mut connection, _file) = left_at(FLAG_CURSOR);
    let forget_names = "ALTER TABLE __drizzle_migrations DROP COLUMN name;
                        ALTER TABLE __drizzle_migrations DROP COLUMN applied_at;";
    connection.execute_batch(forget_names).unwrap();
    // One is found by its time to the second and one, whose time is lost, by hash.
    connection
        .execute_batch(
            "UPDATE __drizzle_migrations SET created_at = created_at + 123 WHERE id = 1;
             UPDATE __drizzle_migrations SET created_at = 5 WHERE id = 2;",
        )
        .unwrap();

    apply_migrations(&mut connection).unwrap();

    let names: Vec<_> = MIGRATIONS.iter().map(|migration| migration.name).collect();
    assert_eq!(
        texts(
            &connection,
            "SELECT name FROM __drizzle_migrations ORDER BY id"
        ),
        names
    );

    connection.execute_batch(forget_names).unwrap();
    connection
        .execute(
            "INSERT INTO __drizzle_migrations (hash, created_at) VALUES ('unknown', 5)",
            [],
        )
        .unwrap();
    assert!(matches!(
        apply_migrations(&mut connection),
        Err(MigrateError::Unmatched(1))
    ));
}

#[test]
fn keeps_search_in_step_as_messages_are_written_and_deleted() {
    let (connection, _file) = migrated();
    insert_message(&connection, "m1", "Quarterly report", "numbers inside");
    insert_message(&connection, "m2", "Lunch", "café on friday");

    assert_eq!(matches(&connection, "quarterly"), ["m1"]);
    // Diacritics are folded, so "cafe" finds "café".
    assert_eq!(matches(&connection, "cafe"), ["m2"]);

    connection
        .execute_batch(
            "UPDATE mail_messages SET subject = 'Annual report' WHERE message_id = 'm1';
             UPDATE mail_messages SET label_ids = '[]' WHERE message_id = 'm2';
             DELETE FROM mail_messages WHERE message_id = 'm2';",
        )
        .unwrap();

    assert!(matches(&connection, "quarterly").is_empty());
    assert_eq!(matches(&connection, "annual"), ["m1"]);
    assert!(matches(&connection, "friday").is_empty());
}

#[test]
fn keeps_indexed_mail_on_upgrade_and_cascades_code_offsets_after_reopening() {
    let (mut connection, file) = left_at(just_before("20261217202640_mail_body_codes"));
    insert_message(&connection, "m1", "Login", "Your number 001379");
    let before = rows(&connection, MESSAGES);

    apply_migrations(&mut connection).unwrap();
    assert_eq!(rows(&connection, MESSAGES), before);
    assert_eq!(matches(&connection, "001379"), ["m1"]);
    assert_eq!(
        number(&connection, "SELECT count(*) FROM mail_body_codes"),
        0
    );
    connection
        .execute_batch("INSERT INTO mail_body_codes VALUES ('a@example.com', 'm1', 12)")
        .unwrap();
    connection.close().unwrap();

    let reopened = open(&file.path);
    assert_eq!(
        number(&reopened, "SELECT \"offset\" FROM mail_body_codes"),
        12
    );
    reopened
        .execute_batch("DELETE FROM mail_messages WHERE message_id = 'm1'")
        .unwrap();
    assert_eq!(number(&reopened, "SELECT count(*) FROM mail_body_codes"), 0);
}

#[test]
fn drops_the_sign_in_kind_and_avatars_but_keeps_the_account_and_its_templates() {
    let (mut connection, _file) = left_at(BASELINE);
    connection
        .execute_batch(
            r#"INSERT INTO mail_accounts (account_id, auth_kind, avatar_url,
                 created_at, credentials, dialect, display_name, email, imap_host,
                 imap_port, imap_security, provider, smtp_host, smtp_port,
                 smtp_security, sort_order, updated_at, username)
               VALUES ('a@example.com', 'password', 'https://example.com/a.png', 1,
                 x'00', 'generic', 'A', 'a@example.com', 'imap.example.com', 993,
                 'tls', 'imap', 'smtp.example.com', 465, 'tls', 1, 1, 'a@example.com');
               INSERT INTO composer_templates (account_email, bcc, body_html,
                 body_text, cc, created_at, id, name, subject, "to", updated_at)
               VALUES ('a@example.com', '[]', '', '', '[]', 1, 't1', 'Hello', '',
                 '[]', 1);"#,
        )
        .unwrap();

    apply_migrations(&mut connection).unwrap();

    let columns = texts(
        &connection,
        "SELECT name FROM pragma_table_info('mail_accounts')",
    );
    assert!(!columns.is_empty());
    assert!(
        !columns
            .iter()
            .any(|name| name == "auth_kind" || name.starts_with("avatar_"))
    );
    assert_eq!(
        rows(
            &connection,
            "SELECT account_id, display_name FROM mail_accounts"
        ),
        [[text("a@example.com"), text("A")]]
    );
    assert_eq!(
        texts(&connection, "SELECT account_email FROM composer_templates"),
        ["a@example.com"]
    );
}

#[test]
fn adds_an_empty_flag_cursor_and_keeps_sync_progress() {
    let (mut connection, _file) = left_at(DROP_OAUTH_COLUMNS);
    connection
        .execute_batch(
            "INSERT INTO mail_mailboxes (account_id, delimiter, path, role, selectable,
               skeleton_floor, synced, uid_next, uid_validity, updated_at)
             VALUES ('a@example.com', '/', 'INBOX', 'inbox', 1, 1, 1, 42, '7', 1)",
        )
        .unwrap();

    apply_migrations(&mut connection).unwrap();

    assert_eq!(
        rows(
            &connection,
            "SELECT path, flag_cursor, skeleton_floor, uid_next FROM mail_mailboxes"
        ),
        [[
            text("INBOX"),
            Value::Null,
            Value::Integer(1),
            Value::Integer(42)
        ]]
    );
}

#[test]
fn adds_an_empty_label_cursor_and_keeps_sync_progress() {
    let (mut connection, _file) =
        left_at(just_before("20261124083947_mail_mailboxes_label_cursor"));
    connection
        .execute_batch(
            "INSERT INTO mail_mailboxes (account_id, delimiter, flag_cursor, path, role,
               selectable, skeleton_floor, synced, uid_next, uid_validity, updated_at)
             VALUES ('a@example.com', '/', 30, 'INBOX', 'inbox', 1, 1, 1, 42, '7', 1)",
        )
        .unwrap();

    apply_migrations(&mut connection).unwrap();

    assert_eq!(
        rows(
            &connection,
            "SELECT path, flag_cursor, label_cursor, skeleton_floor, uid_next FROM mail_mailboxes"
        ),
        [[
            text("INBOX"),
            Value::Integer(30),
            Value::Null,
            Value::Integer(1),
            Value::Integer(42)
        ]]
    );
}

/// A database the previous build left, with a non-Gmail account and a Gmail
/// one, each holding a downloaded body, and the non-Gmail one also a failed
/// body and one never downloaded.
fn upgraded_with_bodies() -> (Connection, TestFile) {
    let (mut connection, file) = left_at(FLAG_CURSOR);

    for (account, dialect, provider) in [
        ("g@example.com", "generic", "icloud"),
        ("m@gmail.com", "gmail", "gmail"),
    ] {
        connection
            .execute(
                "INSERT INTO mail_accounts (account_id, created_at, credentials, dialect,
                   email, imap_host, imap_port, imap_security, provider, smtp_host,
                   smtp_port, smtp_security, sort_order, updated_at, username)
                 VALUES (?1, 0, X'00', ?2, ?1, 'imap.example.com', 993, 'tls', ?3,
                   'smtp.example.com', 465, 'tls', 0, 0, ?1)",
                [account, dialect, provider],
            )
            .unwrap();
    }

    for (account, state, body, id, snippet, subject) in [
        (
            "g@example.com",
            "ready",
            Some("wrongbody"),
            "g-ready",
            "wrongbody",
            "Genericsubject",
        ),
        (
            "g@example.com",
            "failed",
            None,
            "g-failed",
            "",
            "Failedsubject",
        ),
        (
            "m@gmail.com",
            "ready",
            Some("gmailbody"),
            "m-ready",
            "gmailbody",
            "Gmailsubject",
        ),
    ] {
        connection
            .execute(
                r#"INSERT INTO mail_messages (account_id, attachments, bcc_addresses,
                     body_html, body_state, body_text, cc_addresses, from_address,
                     has_attachments, has_blocked_remote_images, headers, is_draft,
                     is_starred, is_unread, label_ids, message_id, received_at,
                     schema_version, sender_authenticated, size, snippet, subject,
                     thread_id, to_addresses, updated_at)
                   VALUES (?1, '[{"filename":"a.pdf","mediaType":"application/pdf","section":"2","size":1}]',
                     '[]', X'00', ?2, ?3, '[]', 'sender@example.com', 1, 1,
                     '[{"name":"List-Unsubscribe","value":"<x>"}]', 0, 0, 1,
                     '["INBOX"]', ?4, 1, 3, 1, 1, ?5, ?6, 't', '[]', 1)"#,
                params![account, state, body, id, snippet, subject],
            )
            .unwrap();
    }

    connection
        .execute_batch(
            r#"INSERT INTO mail_messages (account_id, bcc_addresses, body_state,
                 cc_addresses, from_address, is_draft, is_starred, is_unread, label_ids,
                 message_id, received_at, size, subject, thread_id, to_addresses,
                 updated_at)
               VALUES ('g@example.com', '[]', 'none', '[]', 'sender@example.com', 0, 0,
                 1, '["INBOX"]', 'g-none', 1, 1, 'Pending', 't', '[]', 1)"#,
        )
        .unwrap();

    for (account, message, snippet) in [
        ("g@example.com", "g-ready", "wrongbody"),
        ("m@gmail.com", "m-ready", "gmailbody"),
    ] {
        connection
            .execute(
                r#"INSERT INTO mail_threads (account_id, attachments, from_address,
                     has_attachments, is_in_inbox, is_in_sent, is_in_spam, is_in_trash,
                     is_unread, label_ids, latest_at, latest_message_id, message_count,
                     snippet, subject, thread_id, updated_at)
                   VALUES (?1, '[{"filename":"a.pdf"}]', 'sender@example.com', 1, 1, 0,
                     0, 0, 1, '["INBOX"]', 1, ?2, 1, ?3, 'Subject', 't', 1)"#,
                [account, message, snippet],
            )
            .unwrap();
    }

    apply_migrations(&mut connection).unwrap();

    (connection, file)
}

fn body_of(connection: &Connection, message: &str) -> Vec<Value> {
    connection
        .query_row(
            "SELECT attachments, body_html, body_text, headers, body_state, snippet,
               has_attachments, has_blocked_remote_images, schema_version,
               sender_authenticated
             FROM mail_messages WHERE message_id = ?1",
            [message],
            |row| (0..10).map(|column| row.get(column)).collect(),
        )
        .optional()
        .unwrap()
        .unwrap()
}

#[test]
fn clears_every_body_of_a_non_gmail_account_and_none_of_gmail() {
    let (connection, _file) = upgraded_with_bodies();
    let mut cleared = vec![Value::Null; 4];
    cleared.extend([text("none"), text("")]);
    cleared.extend(vec![Value::Integer(0); 4]);

    for message in ["g-ready", "g-failed", "g-none"] {
        assert_eq!(body_of(&connection, message), cleared, "{message}");
    }

    let gmail = body_of(&connection, "m-ready");
    assert_eq!(gmail[2], text("gmailbody"));
    assert_eq!(gmail[4], text("ready"));
    assert_eq!(gmail[9], Value::Integer(1));
}

#[test]
fn stops_finding_cleared_text_but_still_finds_subjects_and_gmail_bodies() {
    let (connection, _file) = upgraded_with_bodies();

    assert!(matches(&connection, "wrongbody").is_empty());
    assert_eq!(matches(&connection, "Genericsubject"), ["g-ready"]);
    assert_eq!(matches(&connection, "gmailbody"), ["m-ready"]);
}

#[test]
fn clears_the_lists_snippet_and_attachments_for_the_non_gmail_account_only() {
    let (connection, _file) = upgraded_with_bodies();

    assert_eq!(
        rows(
            &connection,
            "SELECT account_id, attachments, has_attachments, otp_message_id, snippet
             FROM mail_threads ORDER BY account_id"
        ),
        [
            [
                text("g@example.com"),
                text("[]"),
                Value::Integer(0),
                Value::Null,
                text("")
            ],
            [
                text("m@gmail.com"),
                text(r#"[{"filename":"a.pdf"}]"#),
                Value::Integer(1),
                Value::Null,
                text("gmailbody")
            ],
        ]
    );
}

/// A database the build before left: messages, one with a whole body.
fn before_bodies_last() -> (Connection, TestFile) {
    let (connection, file) = left_at(RESET_GENERIC_BODIES);
    insert_message(&connection, "m1", "Quarterly report", "numbers inside");
    insert_message(&connection, "m2", "Lunch", "café on friday");
    connection
        .execute_batch(
            "UPDATE mail_messages
             SET attachments = '[]', body_html = X'1f8b08', body_state = 'ready',
                 from_name = 'Ann', headers = '[]', snippet = 'numbers inside'
             WHERE message_id = 'm1'",
        )
        .unwrap();

    (connection, file)
}

/// Each message's columns by name, since the migration changes their order.
fn messages_by_column(connection: &Connection, columns: &[String]) -> Vec<Vec<Value>> {
    rows(
        connection,
        &format!(
            "SELECT rowid, {} FROM mail_messages ORDER BY rowid",
            columns.join(", ")
        ),
    )
}

fn message_columns(connection: &Connection) -> Vec<String> {
    texts(
        connection,
        "SELECT name FROM pragma_table_info('mail_messages')",
    )
}

#[test]
fn moves_bodies_last_and_keeps_every_message_value_and_rowid() {
    let (mut connection, _file) = before_bodies_last();
    let columns = message_columns(&connection);
    let before = messages_by_column(&connection, &columns);

    apply_migrations(&mut connection).unwrap();

    assert_eq!(messages_by_column(&connection, &columns), before);
    let moved = message_columns(&connection);
    assert_eq!(moved.len(), columns.len());
    assert_eq!(moved[..3], ["account_id", "message_id", "thread_id"]);
    assert_eq!(moved[moved.len() - 2..], ["body_text", "body_html"]);
}

#[test]
fn moving_bodies_last_keeps_search_whole_and_in_step() {
    let (mut connection, _file) = before_bodies_last();
    apply_migrations(&mut connection).unwrap();

    check_search_index(&connection);
    assert_eq!(matches(&connection, "quarterly"), ["m1"]);
    assert_eq!(matches(&connection, "cafe"), ["m2"]);

    insert_message(&connection, "m3", "Offsite", "agenda attached");
    connection
        .execute_batch(
            "UPDATE mail_messages SET subject = 'Annual report' WHERE message_id = 'm1';
             DELETE FROM mail_messages WHERE message_id = 'm2';",
        )
        .unwrap();

    assert_eq!(matches(&connection, "agenda"), ["m3"]);
    assert!(matches(&connection, "quarterly").is_empty());
    assert_eq!(matches(&connection, "annual"), ["m1"]);
    assert!(matches(&connection, "friday").is_empty());
}

#[test]
fn moving_bodies_last_keeps_the_tables_indexes_and_triggers() {
    let (mut connection, _file) = before_bodies_last();
    apply_migrations(&mut connection).unwrap();

    assert_eq!(
        texts(
            &connection,
            "SELECT type || ' ' || name FROM sqlite_master
             WHERE tbl_name = 'mail_messages' AND sql IS NOT NULL
               AND type IN ('index', 'trigger') ORDER BY type, name"
        ),
        [
            "index mail_messages_body_queue_idx",
            "index mail_messages_from_idx",
            "index mail_messages_rfc822_idx",
            "index mail_messages_thread_idx",
            "trigger mail_messages_fts_delete",
            "trigger mail_messages_fts_insert",
            "trigger mail_messages_fts_update",
        ]
    );
}

#[test]
fn adds_signature_images_and_keeps_earlier_drafts_from_gaining_a_second_signature() {
    let (mut connection, _file) = left_at(just_before("20261210141251_rich_email_signatures"));
    let signature = r#"{"html":"<p>Best,<br>Ana</p>","text":"Best,\nAna"}"#;
    let html = "<p>Hi</p><p></p><p>Best,<br>Ana</p>";
    let plain = "Hi\n\nBest,\nAna";
    connection
        .execute(
            "INSERT INTO account_settings (account_email, email_signature, updated_at)
             VALUES ('a@example.com', ?1, 1)",
            [signature],
        )
        .unwrap();
    connection
        .execute(
            r#"INSERT INTO mail_drafts (account_email, attachments, bcc, body_html,
                 body_text, cc, created_at, id, kind, signature_account_email,
                 signature_html, signature_text, subject, "to", updated_at)
               VALUES ('a@example.com', '[]', '[]', ?1, ?2, '[]', 1, 'legacy-draft',
                 'new', 'a@example.com', '<p>Best,<br>Ana</p>', ?3, 'Hello',
                 '["b@example.com"]', 1)"#,
            [html, plain, "Best,\nAna"],
        )
        .unwrap();

    apply_migrations(&mut connection).unwrap();

    assert_eq!(
        texts(
            &connection,
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'signature_images'"
        ),
        ["signature_images"]
    );
    assert_eq!(
        texts(&connection, "SELECT email_signature FROM account_settings"),
        [signature]
    );
    assert_eq!(
        rows(
            &connection,
            "SELECT body_html, body_text, signature_removed, signature_snapshot
             FROM mail_drafts WHERE id = 'legacy-draft'"
        ),
        [[text(html), text(plain), Value::Integer(0), Value::Null]]
    );
}
