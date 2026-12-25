//! How migrations are applied. A shipped file is held to by its hash, in `node_files.rs`, so what a
//! single one does to old rows is not repeated here.

use kisa_db::rusqlite::Connection;
use kisa_db::{MIGRATIONS, MigrateError, Migration, apply_migrations, apply_migrations_from};

use crate::support::{TestFile, insert_message, matches, number, open, rows, test_file, texts};

const BASELINE: &str = "20261121231100_baseline";
const FLAG_CURSOR: &str = "20261122123610_flag_cursor";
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
            "mail_changes",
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

/// Reading the mailbox is something the user has to agree to, also one who had chosen a provider. An
/// older app writes the row without knowing of it.
#[test]
fn no_model_may_read_the_mailbox_after_an_upgrade() {
    let (mut connection, _file) = left_at(just_before("20261225140000_ai_may_read_mailbox"));
    let write = "INSERT INTO ai_settings (id, active_provider, updated_at) VALUES (1, 'codex', 1)
                 ON CONFLICT (id) DO UPDATE SET updated_at = 2";
    connection.execute_batch(write).unwrap();

    apply_migrations(&mut connection).unwrap();
    connection.execute_batch(write).unwrap();

    let may_read = "SELECT may_read_mailbox FROM ai_settings";
    assert_eq!(number(&connection, may_read), 0);
}

/// The first styles are the user's to change and delete, so opening the database again must not bring
/// one back.
#[test]
fn writing_styles_come_once_and_their_mail_goes_with_its_account() {
    let (mut connection, file) = left_at(just_before("20261225180000_writing_styles"));
    connection
        .execute_batch(
            "INSERT INTO mail_accounts (account_id, created_at, credentials, dialect, email,
               imap_host, imap_port, imap_security, provider, smtp_host, smtp_port, smtp_security,
               sort_order, updated_at, username)
             SELECT value, 0, x'00', 'gmail', value, 'imap', 993, 'tls', 'gmail', 'smtp', 465,
               'tls', 0, 0, value FROM json_each('[\"a@example.com\",\"b@example.com\"]')",
        )
        .unwrap();
    apply_migrations(&mut connection).unwrap();
    let names = "SELECT name FROM writing_styles ORDER BY position";
    assert_eq!(
        texts(&connection, names),
        ["Professional", "Friendly", "Casual", "Direct"]
    );
    connection
        .execute_batch(
            "DELETE FROM writing_styles WHERE id = 'casual';
             INSERT INTO writing_style_examples (style_id, account_id, text) VALUES
               ('friendly', 'a@example.com', 'from a'), ('friendly', 'b@example.com', 'from b'),
               ('direct', 'b@example.com', 'direct b')",
        )
        .unwrap();
    connection.close().unwrap();

    let mut reopened = open(&file.path);
    apply_migrations(&mut reopened).unwrap();
    assert_eq!(
        texts(&reopened, names),
        ["Professional", "Friendly", "Direct"]
    );

    // How an older app disconnects an account, which knows nothing of styles.
    reopened
        .execute_batch("DELETE FROM mail_accounts WHERE account_id = 'a@example.com'")
        .unwrap();
    let examples = "SELECT text FROM writing_style_examples ORDER BY id";
    assert_eq!(texts(&reopened, examples), ["from b", "direct b"]);
    reopened
        .execute_batch("DELETE FROM writing_styles WHERE id = 'direct'")
        .unwrap();
    assert_eq!(texts(&reopened, examples), ["from b"]);
}
