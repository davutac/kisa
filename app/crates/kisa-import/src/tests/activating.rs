//! What a start does with the import it finds.

use std::fs;
use std::path::PathBuf;

use serde_json::Value;

use super::support::{CURRENT, Profile, imported_key, names_in};
use crate::activation::Activation;

/// A profile whose import waits for this start.
struct Waiting {
    profile: Profile,
    import: crate::DatabaseImport,
}

impl Waiting {
    async fn new() -> Self {
        let profile = Profile::new();
        let import = profile.stage().await;

        Self { profile, import }
    }

    fn manifest(&self) -> Value {
        serde_json::from_slice(&fs::read(self.profile.manifest()).unwrap()).unwrap()
    }

    fn name(&self, field: &str) -> String {
        self.manifest()[field].as_str().unwrap().to_owned()
    }

    fn staged_database(&self) -> PathBuf {
        self.profile.path(&self.name("databaseFile"))
    }

    fn staged_key(&self) -> PathBuf {
        self.profile.path(&self.name("keyFile"))
    }

    fn backup(&self) -> PathBuf {
        self.profile
            .path("backups")
            .join(self.name("backupDirectory"))
    }

    fn record(&self, field: &str, value: Option<&str>) {
        let mut manifest = self.manifest();
        let fields = manifest.as_object_mut().unwrap();
        match value {
            Some(value) => fields.insert(field.into(), value.into()),
            None => fields.remove(field),
        };
        fs::write(self.profile.manifest(), manifest.to_string()).unwrap();
    }

    /// The backup as activation leaves it once it is complete.
    fn write_complete_backup(&self) {
        fs::create_dir_all(self.backup()).unwrap();
        for (name, contents) in CURRENT {
            fs::write(self.backup().join(name), contents).unwrap();
        }
    }

    /// An earlier import's backup: the only copy of what it replaced.
    fn write_other_backup(&self) -> PathBuf {
        let folder = self.profile.path("backups").join(OTHER_BACKUP);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("app.sqlite"), "earlier original").unwrap();

        folder.join("app.sqlite")
    }

    fn activate(&self) -> Option<Activation> {
        self.import.activate_waiting().ok()
    }
}

const OTHER_BACKUP: &str = "before-import-22222222-2222-2222-2222-222222222222";

#[tokio::test]
async fn starts_with_the_current_database_when_the_manifest_cannot_be_read() {
    let profile = Profile::new();
    fs::write(profile.manifest(), "not json").unwrap();
    let import = profile.setup(&std::sync::Arc::default()).build();

    assert_eq!(import.activate_waiting().unwrap(), Activation::Dropped);

    assert!(profile.is_unchanged());
    assert!(!profile.manifest().exists());
}

#[tokio::test]
async fn starts_with_the_current_database_when_the_staged_copy_is_gone_and_nothing_was_swapped() {
    let waiting = Waiting::new().await;
    fs::remove_file(waiting.staged_database()).unwrap();

    assert_eq!(waiting.activate(), Some(Activation::Dropped));

    assert!(waiting.profile.is_unchanged());
    assert!(!waiting.profile.manifest().exists());
    assert_eq!(waiting.profile.staged(), Vec::<String>::new());
    assert!(!waiting.profile.path("backups").exists());
}

/// A manifest from before steps were recorded: how far it got is unknown. The backup folder is
/// made before anything is swapped, so finding it means the swap may have begun and the current
/// pair may not be whole.
#[tokio::test]
async fn keeps_failing_and_deletes_nothing_when_an_unrecorded_imports_copy_is_gone_after_its_swap_began()
 {
    let waiting = Waiting::new().await;
    waiting.record("step", None);
    fs::create_dir_all(waiting.backup()).unwrap();
    fs::remove_file(waiting.staged_database()).unwrap();

    assert_eq!(waiting.activate(), None);

    assert!(waiting.profile.manifest().exists());
    assert!(waiting.staged_key().exists());
    assert!(waiting.profile.is_unchanged());
}

#[tokio::test]
async fn records_that_nothing_is_swapped_when_an_import_is_staged() {
    assert_eq!(Waiting::new().await.name("step"), "pending");
}

#[tokio::test]
async fn drops_an_import_whose_backup_cannot_be_made_leaving_the_current_database_untouched() {
    let waiting = Waiting::new().await;
    // A file where the backups folder belongs: the backup cannot begin.
    fs::write(waiting.profile.path("backups"), "in the way").unwrap();

    assert_eq!(waiting.activate(), Some(Activation::Dropped));

    assert!(waiting.profile.is_unchanged());
    assert!(!waiting.profile.manifest().exists());
    assert_eq!(waiting.profile.staged(), Vec::<String>::new());
}

#[tokio::test]
async fn puts_the_previous_database_key_and_journal_back_when_the_swap_fails_part_way() {
    let waiting = Waiting::new().await;
    // The database swaps, then the key cannot be copied.
    let key = waiting.staged_key();
    fs::remove_file(&key).unwrap();
    fs::create_dir(&key).unwrap();

    assert_eq!(waiting.activate(), Some(Activation::Restored));

    assert!(waiting.profile.is_unchanged());
    assert!(!waiting.profile.manifest().exists());
    assert_eq!(waiting.activate(), Some(Activation::None));
}

/// A crash is not a failure: the staged files are still there, so the swap is carried on. The
/// backup already holds the original and the active file is now the imported one, so the backup
/// must not be made again.
#[tokio::test]
async fn carries_on_a_swap_cut_short_by_a_crash_without_making_the_backup_again() {
    // And one from before steps were recorded, which begins again with the backup.
    for step in [Some("swapping"), None] {
        let waiting = Waiting::new().await;
        waiting.write_complete_backup();
        fs::write(&waiting.profile.database, "imported database").unwrap();
        waiting.record("step", step);
        let backup = waiting.backup().join("app.sqlite");

        assert_eq!(waiting.activate(), Some(Activation::Activated));

        assert_eq!(fs::read_to_string(backup).unwrap(), "current database");
        assert_eq!(waiting.profile.read("app.sqlite"), "imported database");
        assert_eq!(
            waiting.profile.active_key().as_bytes(),
            imported_key().as_bytes()
        );
    }
}

#[tokio::test]
async fn finishes_a_restore_that_was_cut_short_without_activating_the_import() {
    let waiting = Waiting::new().await;
    waiting.write_complete_backup();
    // The database was already moved back; the key and journal were not.
    fs::remove_file(waiting.backup().join("app.sqlite")).unwrap();
    fs::write(waiting.profile.path("app.sqlite.key"), "imported").unwrap();
    fs::remove_file(waiting.profile.path("app.sqlite-wal")).unwrap();
    waiting.record("step", Some("restoring"));

    assert_eq!(waiting.activate(), Some(Activation::Restored));

    assert!(waiting.profile.is_unchanged());
    assert!(!waiting.profile.manifest().exists());
}

#[tokio::test]
async fn fails_and_deletes_nothing_when_a_begun_swap_can_neither_finish_nor_be_undone() {
    let waiting = Waiting::new().await;
    fs::remove_file(waiting.staged_database()).unwrap();
    waiting.record("step", Some("swapping"));

    let error = waiting.import.activate_waiting().unwrap_err();

    assert_eq!(error.to_string(), "Could not import the database");
    assert_eq!(waiting.name("step"), "swapping");
    assert!(waiting.profile.is_unchanged());
    assert!(waiting.staged_key().exists());
}

/// The folder a drop deletes, and a restore moves files out of, is named by the manifest. It must
/// be the one this import made.
#[tokio::test]
async fn never_touches_a_backup_folder_the_import_did_not_make_whatever_its_manifest_names() {
    let waiting = Waiting::new().await;
    let other = waiting.write_other_backup();
    let staged = waiting.staged_database();
    waiting.record("backupDirectory", Some(OTHER_BACKUP));
    fs::remove_file(staged).unwrap();

    assert_eq!(waiting.activate(), Some(Activation::Dropped));

    assert_eq!(fs::read_to_string(other).unwrap(), "earlier original");
    assert!(waiting.profile.is_unchanged());
}

#[tokio::test]
async fn removes_its_own_half_made_backup_on_a_drop_and_leaves_a_neighbouring_backup_alone() {
    let waiting = Waiting::new().await;
    let other = waiting.write_other_backup();
    let own = waiting.backup();
    fs::create_dir_all(&own).unwrap();
    fs::write(own.join("app.sqlite.partial"), "curr").unwrap();
    fs::remove_file(waiting.staged_database()).unwrap();

    assert_eq!(waiting.activate(), Some(Activation::Dropped));

    assert!(!own.exists());
    assert_eq!(fs::read_to_string(other).unwrap(), "earlier original");
}

#[tokio::test]
async fn refuses_to_discard_an_import_whose_swap_has_begun() {
    let waiting = Waiting::new().await;
    waiting.record("step", Some("swapping"));

    assert_eq!(
        waiting.import.discard().await,
        Err("Could not discard the import".into())
    );

    assert_eq!(waiting.name("step"), "swapping");
    assert_eq!(waiting.profile.staged().len(), 2);
}

/// A copy cut short by a crash must not stand in for the backup: the next step removes the current
/// database.
#[tokio::test]
async fn never_takes_a_copy_that_was_cut_short_for_the_backup() {
    let waiting = Waiting::new().await;
    let backup = waiting.backup();
    fs::create_dir_all(&backup).unwrap();
    fs::write(backup.join("app.sqlite.partial"), "curr").unwrap();

    assert_eq!(waiting.activate(), Some(Activation::Activated));

    assert_eq!(
        fs::read_to_string(backup.join("app.sqlite")).unwrap(),
        "current database"
    );
    assert_eq!(
        names_in(&backup),
        ["app.sqlite", "app.sqlite-wal", "app.sqlite.key"]
    );
}

#[tokio::test]
async fn removes_staged_copies_that_no_manifest_names_and_nothing_else() {
    let profile = Profile::new();
    let orphan = "app.sqlite.import-11111111-1111-1111-1111-111111111111";
    let backup_of_orphan = format!("{orphan}.bak");
    let kept = [
        "app.dev.sqlite.import-11111111-1111-1111-1111-111111111111",
        "app.sqlite.import-notes.txt",
        "app.sqlite.imported",
        &backup_of_orphan,
    ];
    for suffix in ["", "-wal", "-shm", ".key"] {
        fs::write(profile.path(&format!("{orphan}{suffix}")), "x").unwrap();
    }
    for name in kept {
        fs::write(profile.path(name), "x").unwrap();
    }
    let import = profile.setup(&std::sync::Arc::default()).build();

    assert_eq!(import.activate_waiting().unwrap(), Activation::None);

    let names = profile.names();
    let left: Vec<_> = names
        .iter()
        .filter(|name| name.starts_with(orphan))
        .collect();
    assert_eq!(left, [&backup_of_orphan]);
    assert!(
        kept.iter()
            .all(|kept| names.iter().any(|name| name == kept))
    );
    assert!(profile.is_unchanged());
}
