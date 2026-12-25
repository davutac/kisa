//! What the Electron app, 0.2.4, leaves and exports, brought over.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kisa_contracts::{AccountId, SealContext, SealError, Sealer};
use kisa_db::rusqlite::Connection;
use kisa_db::{
    DatabaseKey, MIGRATIONS, Migration, PageCache, apply_migrations, apply_migrations_from,
    open_encrypted,
};
use kisa_secrets::SignIn;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use super::support::{FakeShell, Profile, sealer};
use crate::activation::Activation;
use crate::files::with_suffix;
use crate::prepare::{PrepareError, prepare_database};
use crate::recovery_key;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/tests/fixtures")
        .join(name)
}

/// Made up. The files in `fixtures` are encrypted with it.
fn exported_key() -> DatabaseKey {
    let bytes: Vec<u8> = (0..32u32).map(|index| (index * 5 + 1) as u8).collect();
    DatabaseKey::from_bytes(&bytes).unwrap()
}

fn copy_exported_database(to: &Path) {
    for suffix in ["", "-wal"] {
        let name = format!("electron.sqlite{suffix}");
        fs::copy(fixture(&name), with_suffix(to, suffix)).unwrap();
    }
}

fn open(path: &Path) -> Connection {
    open_encrypted(path, &exported_key(), PageCache::Writer).unwrap()
}

fn prepare(database: &Path, key: &DatabaseKey, sealer: &dyn Sealer) -> Result<(), PrepareError> {
    prepare_database(database, key, sealer, &CancellationToken::new())
}

/// The first column of every row, as text.
fn texts(connection: &Connection, sql: &str) -> Vec<String> {
    connection
        .prepare(sql)
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[tokio::test]
async fn an_electron_apps_database_and_recovery_key_are_brought_over_whole() {
    let mut profile = Profile::new();
    copy_exported_database(&profile.source);
    profile.recovery_key = fixture("electron.kisa-key");
    let mut setup = profile.setup(&FakeShell::answering(false));
    setup.prepare = Box::new(prepare_database);
    let import = setup.build();
    let session = profile.choose_files(&import).await;

    assert_eq!(import.import(&session).await, Ok(()));
    assert_eq!(import.activate_waiting().unwrap(), Activation::Activated);

    assert_eq!(profile.active_key().as_bytes(), exported_key().as_bytes());
    let connection = open(&profile.database);
    assert_eq!(
        texts(
            &connection,
            "SELECT message_id FROM mail_messages ORDER BY 1"
        ),
        ["in-file", "in-log"]
    );
    assert_eq!(
        texts(
            &connection,
            "SELECT m.message_id FROM mail_messages_fts f
             JOIN mail_messages m ON m.rowid = f.rowid
             WHERE mail_messages_fts MATCH 'only'"
        ),
        ["in-log"]
    );
    assert_eq!(texts(&connection, "PRAGMA integrity_check"), ["ok"]);

    // The other app's files are as they were.
    for suffix in ["", "-wal"] {
        let name = format!("electron.sqlite{suffix}");
        assert!(
            fs::read(with_suffix(&profile.source, suffix)).unwrap()
                == fs::read(fixture(&name)).unwrap()
        );
    }
}

#[test]
fn accounts_come_over_without_a_sign_in_that_this_app_cannot_open() {
    let profile = Profile::empty();
    copy_exported_database(&profile.source);

    prepare(&profile.source, &exported_key(), &*profile.sealer).unwrap();

    let connection = open(&profile.source);
    let accounts: Vec<(String, Vec<u8>, String)> = connection
        .prepare("SELECT account_id, credentials, imap_host FROM mail_accounts ORDER BY sort_order")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        accounts,
        ["work@example.com", "personal@example.com"].map(|id| (
            id.to_owned(),
            vec![],
            "imap.example.com".to_owned()
        ))
    );
    // What asks the user to sign in again, rather than a failure worth retrying.
    let id = AccountId::new("work@example.com").unwrap();
    let opened = SignIn::open(&*profile.sealer, &id, &accounts[0].1);
    assert_eq!(opened.err(), Some(SealError::Unreadable));
}

#[test]
fn an_account_keeps_a_sign_in_this_app_sealed_itself_and_no_other_accounts() {
    let profile = Profile::empty();
    copy_exported_database(&profile.source);
    let work = AccountId::new("work@example.com").unwrap();
    let sealed = SignIn::Password("made up".to_owned().into())
        .seal(&*profile.sealer, &work)
        .unwrap();
    // The same blob in both rows opens only in the one it was sealed for.
    open(&profile.source)
        .execute("UPDATE mail_accounts SET credentials = ?1", [&sealed])
        .unwrap();

    prepare(&profile.source, &exported_key(), &*profile.sealer).unwrap();

    let kept: Vec<Vec<u8>> = open(&profile.source)
        .prepare("SELECT credentials FROM mail_accounts ORDER BY sort_order")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(kept, [sealed, vec![]]);
}

/// Stands in for a credential store that is locked now.
struct Locked;

impl Sealer for Locked {
    fn seal(&self, _: SealContext<'_>, _: &[u8]) -> Result<Vec<u8>, SealError> {
        Err(SealError::Unavailable)
    }

    fn open(&self, _: SealContext<'_>, _: &[u8]) -> Result<Zeroizing<Vec<u8>>, SealError> {
        Err(SealError::Unavailable)
    }
}

#[tokio::test]
async fn a_locked_credential_store_ends_the_import_without_losing_a_sign_in() {
    let mut profile = Profile::new();
    copy_exported_database(&profile.source);
    profile.recovery_key = fixture("electron.kisa-key");
    let mut setup = profile.setup(&Arc::default());
    setup.sealer = Arc::new(Locked);
    setup.prepare = Box::new(prepare_database);
    let import = setup.build();
    let session = profile.choose_files(&import).await;

    // Not the words for a database that does not open: nothing is wrong with it.
    assert_eq!(
        import.import(&session).await,
        Err("Could not import the database".into())
    );
    assert_eq!(profile.staged(), Vec::<String>::new());
    assert!(profile.is_unchanged());
}

#[test]
fn scheduled_mail_that_was_not_sent_waits_for_the_user() {
    let profile = Profile::empty();
    copy_exported_database(&profile.source);

    prepare(&profile.source, &exported_key(), &*profile.sealer).unwrap();

    // The draft's id is the status it had.
    let rows = texts(
        &open(&profile.source),
        "SELECT concat_ws(' ', draft_id, '->', status, attention_reason,
           'attempt', ifnull(attempt_id, 'none'), 'next', ifnull(next_attempt_at, 'none'),
           'notified', ifnull(notified_at, 'none'), 'revision', revision)
         FROM scheduled_messages ORDER BY rowid",
    );
    let held = "attention outcome-unknown attempt none next none notified none revision 4";
    assert_eq!(
        rows,
        [
            format!("scheduled -> {held}"),
            format!("preparing -> {held}"),
            format!("sending -> {held}"),
            "attention -> attention delivery-rejected attempt none next none notified 5 revision 3"
                .into(),
            "sent -> sent attempt none next none notified 5 revision 3".into(),
        ]
    );
}

/// The app it came from makes them itself. Made a second time they would undo what came after.
#[test]
fn changes_the_other_app_still_has_to_make_are_not_taken_over() {
    let profile = Profile::empty();
    copy_exported_database(&profile.source);
    prepare(&profile.source, &exported_key(), &*profile.sealer).unwrap();
    open(&profile.source)
        .execute_batch(
            "INSERT INTO mail_changes (account_id, action, copies, created_at, message_ids,
               thread_ids)
             SELECT account_id, '\"Trash\"', '[]', 1, '[]', '[]' FROM mail_accounts LIMIT 1",
        )
        .unwrap();

    prepare(&profile.source, &exported_key(), &*profile.sealer).unwrap();

    assert_eq!(
        texts(
            &open(&profile.source),
            "SELECT cast(count(*) AS text) FROM mail_changes"
        ),
        ["0"]
    );
}

#[test]
fn refuses_what_is_not_a_kisa_database_with_its_key() {
    let folder = tempfile::tempdir().unwrap();
    let wrong_key = folder.path().join("wrong-key.sqlite");
    copy_exported_database(&wrong_key);
    let empty = folder.path().join("empty.sqlite");
    fs::write(&empty, "").unwrap();
    let noise = folder.path().join("noise.sqlite");
    fs::write(&noise, [0x5a; 8192]).unwrap();

    // From before the mail engine: the same table, made by another history.
    let old = folder.path().join("old.sqlite");
    let mut connection = open(&old);
    let history = [Migration {
        name: "20250101000000_before_the_mail_engine",
        sql: "CREATE TABLE mail_accounts (id TEXT)",
    }];
    apply_migrations_from(&mut connection, &history).unwrap();
    drop(connection);

    let other_key = DatabaseKey::from_bytes(&[9; 32]).unwrap();
    for (database, key) in [
        (&wrong_key, &other_key),
        (&empty, &exported_key()),
        (&noise, &exported_key()),
        (&old, &exported_key()),
    ] {
        let refused = prepare(database, key, &*sealer());
        assert!(
            matches!(refused, Err(PrepareError::Refused(_))),
            "{refused:?}"
        );
    }
}

#[test]
fn brings_an_older_schema_up_to_date_and_leaves_no_log_behind() {
    let folder = tempfile::tempdir().unwrap();
    let database = folder.path().join("older.sqlite");
    let mut connection = open(&database);
    apply_migrations_from(&mut connection, &MIGRATIONS[..4]).unwrap();
    drop(connection);

    prepare(&database, &exported_key(), &*sealer()).unwrap();

    // The file alone is the whole database: activation takes nothing else.
    let log = with_suffix(&database, "-wal");
    assert!(!log.exists() || fs::metadata(&log).unwrap().len() == 0);
    let mut connection = open(&database);
    let names = "SELECT name FROM __drizzle_migrations ORDER BY id";
    let before = texts(&connection, names);
    apply_migrations(&mut connection).unwrap();
    assert_eq!(before.len(), MIGRATIONS.len());
    assert_eq!(texts(&connection, names), before);
}

#[test]
fn a_recovery_key_exported_by_the_electron_app_is_read_and_written_alike() {
    let path = fixture("electron.kisa-key");

    let key = recovery_key::read(&path).unwrap();

    assert_eq!(key.as_bytes(), exported_key().as_bytes());
    assert_eq!(
        *recovery_key::encode(&key).unwrap(),
        fs::read(&path).unwrap()
    );
}
