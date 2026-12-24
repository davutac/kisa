//! Real databases, with the process dying at every step in turn.

use std::fs;
use std::path::Path;

use kisa_db::rusqlite::Connection;
use kisa_db::{
    DatabaseKey, KeySealer, PageCache, apply_migrations, database_key_path, open_encrypted,
    seal_database_key,
};
use kisa_secrets::KeyFileSealer;

use super::probe::{Probe, Tree};
use super::support::{FakeShell, Profile, names_in};
use crate::activation::{Activation, activate};
use crate::files::{Files, with_suffix};
use crate::prepare::prepare_database;
use crate::recovery_key::encode;

/// A mailbox with one template in its file and another only in its log, as a crash leaves it.
fn write_mailbox(path: &Path, name: &str, key: &DatabaseKey) {
    let folder = tempfile::tempdir().unwrap();
    let original = folder.path().join("mail.sqlite");
    let mut connection = open_encrypted(&original, key, PageCache::Writer).unwrap();
    apply_migrations(&mut connection).unwrap();
    let add = |connection: &Connection, id: &str| {
        connection
            .execute(
                "INSERT INTO composer_templates (id, name, subject, body_html, body_text, \"to\",
                   cc, bcc, created_at, updated_at)
                 VALUES (?1, ?1, '', '', '', '[]', '[]', '[]', 0, 0)",
                [id],
            )
            .unwrap();
    };
    add(&connection, &format!("{name} in file"));
    connection
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
        .unwrap();
    add(&connection, &format!("{name} in log"));

    for suffix in ["", "-wal"] {
        fs::copy(with_suffix(&original, suffix), with_suffix(path, suffix)).unwrap();
    }
}

struct Mailboxes {
    profile: Profile,
    before: Tree,
}

impl Mailboxes {
    fn new() -> Self {
        let profile = Profile::empty();
        let current_key = DatabaseKey::from_bytes(&[1; 32]).unwrap();
        let imported_key = DatabaseKey::from_bytes(&[2; 32]).unwrap();
        write_mailbox(&profile.database, "current", &current_key);
        let sealer: &dyn KeySealer = &KeyFileSealer(&*profile.sealer);
        seal_database_key(&database_key_path(&profile.database), &current_key, sealer).unwrap();
        write_mailbox(&profile.source, "imported", &imported_key);
        fs::write(&profile.recovery_key, encode(&imported_key).unwrap()).unwrap();
        let before = Tree::read(profile.folder.path());

        Self { profile, before }
    }

    /// Puts the folder back as `tree` has it.
    fn reset(&self, tree: &Tree) {
        let folder = self.profile.folder.path();
        for name in names_in(folder) {
            let path = folder.join(name);
            if path.is_dir() {
                fs::remove_dir_all(path).unwrap();
            } else {
                fs::remove_file(path).unwrap();
            }
        }
        tree.write(folder);
    }

    /// Runs an import that waits for a restart, unless `files` stops it.
    async fn import(&self, files: Files) -> bool {
        let mut setup = self.profile.setup(&FakeShell::answering(false));
        setup.files = files;
        setup.prepare = Box::new(prepare_database);
        let import = setup.build();
        let session = self.profile.choose_files(&import).await;

        import.import(&session).await.is_ok()
    }

    /// Starts the app as the user would after a crash, and says whose mail it then has. Fails if
    /// the database does not open with its key or lacks any of it.
    fn start(&self) -> (Activation, &'static str) {
        let database = &self.profile.database;
        let activation = activate(&Files::default(), database, true).unwrap();
        let connection =
            open_encrypted(database, &self.profile.active_key(), PageCache::Writer).unwrap();
        let ids: Vec<String> = connection
            .prepare("SELECT id FROM composer_templates ORDER BY id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let integrity: String = connection
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .unwrap();
        assert_eq!(integrity, "ok");
        assert_eq!(self.profile.staged(), Vec::<String>::new());
        assert!(!self.profile.manifest().exists());

        for name in ["current", "imported"] {
            if ids == [format!("{name} in file"), format!("{name} in log")] {
                return (activation, name);
            }
        }

        panic!("the mailbox is not whole: {ids:?}");
    }

    /// Dies at every step of the start from `waiting`, then starts again.
    fn crash_every_start(&self, waiting: &Tree) -> Vec<(Activation, &'static str)> {
        let mut endings = Vec::new();

        for step in 0.. {
            self.reset(waiting);
            let probe = Probe::stopping_at(self.profile.folder.path(), step);
            let _ = activate(&probe.files(), &self.profile.database, true);

            if !probe.has_stopped() {
                break;
            }

            let ending = self.start();
            if !endings.contains(&ending) {
                endings.push(ending);
            }
        }

        endings
    }
}

#[tokio::test]
async fn an_import_that_dies_at_any_step_leaves_the_current_mail_or_a_whole_import() {
    let mailboxes = Mailboxes::new();
    let mut endings = Vec::new();

    for step in 0.. {
        mailboxes.reset(&mailboxes.before);
        let probe = Probe::stopping_at(mailboxes.profile.folder.path(), step);
        mailboxes.import(probe.files()).await;

        if !probe.has_stopped() {
            break;
        }

        let ending = mailboxes.start();
        if !endings.contains(&ending) {
            endings.push(ending);
        }
    }

    // Until the manifest is in place there is nothing to activate; from then on it is whole.
    assert_eq!(
        endings,
        [
            (Activation::None, "current"),
            (Activation::Activated, "imported")
        ]
    );
}

#[tokio::test]
async fn an_activation_that_dies_at_any_step_is_carried_on() {
    let mailboxes = Mailboxes::new();
    assert!(mailboxes.import(Files::default()).await);
    let waiting = Tree::read(mailboxes.profile.folder.path());

    let endings = mailboxes.crash_every_start(&waiting);

    // Dying while the finished import's leftovers are removed leaves nothing to activate.
    assert_eq!(
        endings,
        [
            (Activation::Activated, "imported"),
            (Activation::None, "imported")
        ]
    );
}

#[tokio::test]
async fn undoing_a_failed_swap_that_dies_at_any_step_is_carried_on() {
    let mailboxes = Mailboxes::new();
    assert!(mailboxes.import(Files::default()).await);
    // The database swaps, then the key cannot be copied.
    let staged = mailboxes.profile.staged();
    let key = staged.iter().find(|name| name.ends_with(".key")).unwrap();
    let key = mailboxes.profile.path(key);
    fs::remove_file(&key).unwrap();
    fs::create_dir(&key).unwrap();
    let waiting = Tree::read(mailboxes.profile.folder.path());

    let mut endings = Vec::new();
    for step in 0.. {
        mailboxes.reset(&waiting);
        let probe = Probe::stopping_at(mailboxes.profile.folder.path(), step);
        let _ = activate(&probe.files(), &mailboxes.profile.database, true);
        let has_stopped = probe.has_stopped();
        // The folder in the key's place is the test's own, and no sweep takes it.
        let activation = activate(&Files::default(), &mailboxes.profile.database, true).unwrap();
        fs::remove_dir(&key).unwrap();
        let (_, mail) = mailboxes.start();
        assert_eq!(mail, "current", "after step {step}");

        if !endings.contains(&activation) {
            endings.push(activation);
        }
        if !has_stopped {
            break;
        }
    }

    assert_eq!(endings, [Activation::Restored, Activation::None]);
}
