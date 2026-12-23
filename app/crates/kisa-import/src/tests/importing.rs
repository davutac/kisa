//! Choosing files, running an import, and what is said about one that waits.

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kisa_contracts::{
    DEMO_MODE_REFUSAL, ImportFileKind, ImportProgress, ImportSessionId, ImportState, ImportStatus,
    RestartKind, UserError,
};
use tokio::sync::oneshot;

use super::probe::Probe;
use super::support::{FakeShell, Profile, imported_key, names_in, recorder, user_file};
use crate::activation::Activation;
use crate::files::with_suffix;
use crate::import::DatabaseImport;
use crate::prepare::PrepareError;

fn failed() -> UserError {
    "Could not import the database".into()
}

async fn state(import: &DatabaseImport) -> ImportState {
    import.status().await.unwrap().state
}

#[tokio::test]
async fn validates_a_staged_copy_and_activates_it_on_restart_with_a_backup() {
    let profile = Profile::new();
    let shell = FakeShell::answering(false);
    shell.chosen_files.lock().unwrap().extend([
        Some(profile.source.clone()),
        Some(profile.recovery_key.clone()),
    ]);
    let (events, progress) = recorder();
    let validated = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&validated);
    let mut setup = profile.setup(&shell);
    setup.events = events;
    setup.prepare = Box::new(move |staged, key, _, _| {
        let contents = fs::read_to_string(staged).unwrap();
        seen.lock()
            .unwrap()
            .push((contents, key.as_bytes().to_vec()));
        Ok(())
    });
    let import = setup.build();

    let session = import.begin().unwrap();
    for (kind, name) in [
        (ImportFileKind::Database, "source.sqlite"),
        (ImportFileKind::RecoveryKey, "source.kisa-key"),
    ] {
        let shown = import.select_file(&session, kind).await;
        assert_eq!(shown, Ok(Some(name.to_owned())));
    }
    assert_eq!(import.import(&session).await, Ok(()));

    assert!(profile.is_unchanged());
    assert_eq!(
        *validated.lock().unwrap(),
        [("imported database".to_owned(), vec![7; 32])]
    );
    assert_eq!(
        *progress.lock().unwrap(),
        [
            ImportProgress::Copying,
            ImportProgress::Validating,
            ImportProgress::Preparing,
            ImportProgress::Ready
        ]
    );

    assert_eq!(import.activate_waiting().unwrap(), Activation::Activated);

    let backups = names_in(&profile.path("backups"));
    assert_eq!(backups.len(), 1);
    let backup = |name: &str| profile.read(&format!("backups/{}/{name}", backups[0]));
    assert_eq!(profile.read("app.sqlite"), "imported database");
    assert_eq!(profile.active_key().as_bytes(), imported_key().as_bytes());
    assert!(!profile.path("app.sqlite-wal").exists());
    assert_eq!(backup("app.sqlite"), "current database");
    assert_eq!(backup("app.sqlite.key"), "current sealed key");
    assert_eq!(backup("app.sqlite-wal"), "current wal");
    assert_eq!(profile.staged(), Vec::<String>::new());
    assert!(!profile.manifest().exists());
}

#[tokio::test]
async fn cancels_a_selection_session_before_import_starts() {
    let profile = Profile::new();
    let shell = Arc::new(FakeShell::default());
    let import = profile.setup(&shell).build();
    let session = profile.choose_files(&import).await;

    import.cancel(&session);

    assert_eq!(import.import(&session).await, Err(failed()));
    assert_eq!(shell.file_dialogs.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn keeps_the_session_open_when_a_file_picker_is_cancelled() {
    let profile = Profile::new();
    let shell = Arc::new(FakeShell::default());
    shell.chosen_files.lock().unwrap().push_back(None);
    let import = profile.setup(&shell).build();
    let session = import.begin().unwrap();
    let kind = ImportFileKind::Database;

    assert_eq!(import.select_file(&session, kind).await, Ok(None));
    assert_eq!(
        import
            .attach_file(&session, kind, user_file(&profile.source))
            .await,
        Ok(Some("source.sqlite".into()))
    );
}

#[tokio::test]
async fn rejects_a_dropped_file_that_does_not_match_its_import_slot() {
    let profile = Profile::new();
    let import = profile.setup(&Arc::default()).build();
    let session = import.begin().unwrap();
    let folder = profile.path("folder.sqlite");
    fs::create_dir(&folder).unwrap();

    for (kind, path) in [
        (ImportFileKind::RecoveryKey, &profile.source),
        (ImportFileKind::Database, &profile.recovery_key),
        (ImportFileKind::Database, &folder),
    ] {
        let taken = import.attach_file(&session, kind, user_file(path)).await;
        assert_eq!(taken, Err(failed()));
    }
}

#[tokio::test]
async fn attaches_dropped_files_without_returning_their_paths() {
    let profile = Profile::new();
    let import = profile.setup(&Arc::default()).build();
    let session = import.begin().unwrap();

    for (kind, path, name) in [
        (ImportFileKind::Database, &profile.source, "source.sqlite"),
        (
            ImportFileKind::RecoveryKey,
            &profile.recovery_key,
            "source.kisa-key",
        ),
    ] {
        let taken = import.attach_file(&session, kind, user_file(path)).await;
        assert_eq!(taken, Ok(Some(name.to_owned())));
    }

    // Another session's files are not this one's.
    let other = ImportSessionId::new("other").unwrap();
    assert_eq!(import.import(&other).await, Err(failed()));
}

#[tokio::test]
async fn refuses_the_current_database_however_it_is_named() {
    let profile = Profile::new();
    let twin = profile.path("twin.sqlite");
    fs::hard_link(&profile.database, &twin).unwrap();
    let names = vec![profile.database.clone(), twin];
    // On Windows only an administrator may make a link.
    #[cfg(unix)]
    let names = {
        let link = profile.path("link.sqlite");
        std::os::unix::fs::symlink(&profile.database, &link).unwrap();
        [names, vec![link]].concat()
    };

    for path in names {
        let import = profile.setup(&Arc::default()).build();
        let session = profile.choose_files(&import).await;
        let kind = ImportFileKind::Database;
        import
            .attach_file(&session, kind, user_file(&path))
            .await
            .unwrap();

        assert_eq!(import.import(&session).await, Err(failed()));
        assert_eq!(profile.staged(), Vec::<String>::new());
    }
}

#[tokio::test]
async fn refuses_to_import_into_a_demo() {
    let profile = Profile::new();
    let mut setup = profile.setup(&Arc::default());
    setup.options.is_demo = true;

    assert_eq!(setup.build().begin(), Err(DEMO_MODE_REFUSAL.into()));
}

#[tokio::test]
async fn quits_without_relaunching_in_development() {
    let profile = Profile::new();
    let shell = FakeShell::answering(true);
    let mut setup = profile.setup(&shell);
    setup.options.is_development = true;
    let import = setup.build();
    let session = profile.choose_files(&import).await;

    assert_eq!(import.import(&session).await, Ok(()));

    assert_eq!(shell.restarts(), (0, 1));
    let question = &shell.questions.lock().unwrap()[0];
    assert_eq!(
        (question.accept.as_str(), question.refuse.as_str()),
        ("Quit Now", "Later")
    );
}

#[tokio::test]
async fn relaunches_a_packaged_app_after_staging_the_import() {
    let profile = Profile::new();
    let shell = FakeShell::answering(true);
    let import = profile.setup(&shell).build();
    let session = profile.choose_files(&import).await;

    assert_eq!(import.import(&session).await, Ok(()));

    // Relaunching quits first, through the same closing steps.
    assert_eq!(shell.restarts(), (1, 0));
    let question = &shell.questions.lock().unwrap()[0];
    assert_eq!(
        (question.accept.as_str(), question.refuse.as_str()),
        ("Restart Now", "Later")
    );
}

#[tokio::test]
async fn leaves_the_active_database_untouched_when_validation_fails() {
    let profile = Profile::new();
    let mut setup = profile.setup(&Arc::default());
    setup.prepare = Box::new(|_, _, _, _| Err(PrepareError::Refused("wrong key".into())));
    let import = setup.build();
    let session = profile.choose_files(&import).await;

    let error = import.import(&session).await.unwrap_err();

    assert_eq!(
        error.message(),
        "This database could not be opened with its recovery key. Databases from Kisa versions before the IMAP mail engine can't be imported."
    );
    assert!(profile.is_unchanged());
    assert!(!profile.manifest().exists());
    assert_eq!(profile.staged(), Vec::<String>::new());
    assert_eq!(state(&import).await, ImportState::None);
}

#[tokio::test]
async fn reports_a_waiting_import_from_the_manifest_and_what_restarting_will_do() {
    let profile = Profile::new();
    let fresh = profile.setup(&Arc::default()).build();
    assert_eq!(
        fresh.status().await,
        Ok(ImportStatus {
            restart: RestartKind::Relaunch,
            state: ImportState::None
        })
    );

    profile.stage().await;

    // Asked of one that did not run it, as after a restart.
    let mut development = profile.setup(&Arc::default());
    development.options.is_development = true;
    for (import, restart) in [
        (fresh, RestartKind::Relaunch),
        (development.build(), RestartKind::Quit),
    ] {
        let state = ImportState::RestartPending;
        assert_eq!(import.status().await, Ok(ImportStatus { restart, state }));
    }
}

#[tokio::test]
async fn reports_an_import_as_running_until_its_restart_prompt_is_answered() {
    let profile = Profile::new();
    let shell = Arc::new(FakeShell::default());
    let import = profile.setup(&shell).build();
    let session = profile.choose_files(&import).await;
    let running = tokio::spawn({
        let import = import.clone();
        async move { import.import(&session).await }
    });
    shell.asked.notified().await;

    assert_eq!(state(&import).await, ImportState::Importing);
    assert_eq!(import.begin(), Err(failed()));
    assert_eq!(
        import.discard().await,
        Err("Could not discard the import".into())
    );

    let answer = shell.held.lock().unwrap().take().unwrap();
    answer(Ok(false));
    assert_eq!(running.await.unwrap(), Ok(()));
    assert_eq!(state(&import).await, ImportState::RestartPending);
}

#[tokio::test]
async fn discards_a_waiting_import_and_leaves_the_current_database_alone() {
    let profile = Profile::new();
    let import = profile.stage().await;

    assert_eq!(import.discard().await, Ok(()));

    assert_eq!(state(&import).await, ImportState::None);
    assert_eq!(profile.staged(), Vec::<String>::new());
    assert_eq!(import.activate_waiting().unwrap(), Activation::None);
    assert!(profile.is_unchanged());
}

/// A manifest left pointing at files already removed fails every later start, so it has to go
/// before them.
#[tokio::test]
async fn removes_the_manifest_first_so_a_discard_that_fails_part_way_cannot_block_the_next_start() {
    let profile = Profile::new();
    let import = profile.stage().await;
    let staged = profile.staged();
    let key = profile.path(staged.iter().find(|name| name.ends_with(".key")).unwrap());
    // A folder with something in it where the staged key was: removing it as a file fails.
    fs::remove_file(&key).unwrap();
    fs::create_dir(&key).unwrap();
    fs::write(key.join("blocker"), "x").unwrap();

    assert_eq!(
        import.discard().await,
        Err("Could not discard the import".into())
    );

    assert_eq!(state(&import).await, ImportState::None);
    assert_eq!(import.activate_waiting().unwrap(), Activation::None);
    assert!(profile.is_unchanged());
}

#[tokio::test]
async fn discards_a_manifest_it_cannot_read_so_the_next_start_is_not_blocked() {
    let profile = Profile::new();
    let import = profile.setup(&Arc::default()).build();
    fs::write(profile.manifest(), "not json").unwrap();
    assert_eq!(state(&import).await, ImportState::RestartPending);

    assert_eq!(import.discard().await, Ok(()));

    assert_eq!(state(&import).await, ImportState::None);
    assert_eq!(import.activate_waiting().unwrap(), Activation::None);
    assert!(profile.is_unchanged());
}

#[tokio::test]
async fn restarts_for_a_waiting_import() {
    let profile = Profile::new();
    profile.stage().await;

    for (is_development, restarts) in [(false, (1, 0)), (true, (0, 1))] {
        let shell = Arc::new(FakeShell::default());
        let mut setup = profile.setup(&shell);
        setup.options.is_development = is_development;

        assert_eq!(setup.build().restart().await, Ok(()));
        assert_eq!(shell.restarts(), restarts);
    }
}

#[tokio::test]
async fn refuses_to_restart_when_no_import_is_waiting() {
    let profile = Profile::new();
    let shell = Arc::new(FakeShell::default());

    assert_eq!(
        profile.setup(&shell).build().restart().await,
        Err("Could not restart to finish the import".into())
    );
    assert_eq!(shell.restarts(), (0, 0));
}

#[tokio::test]
async fn leaves_a_running_imports_copy_alone_then_stops_it_on_quit_and_removes_the_copy() {
    let profile = Profile::new();
    let (validating, begun) = oneshot::channel();
    let validating = Mutex::new(Some(validating));
    // Only the test's end lets the validation go on, long after the stop.
    let (_release, held) = mpsc::channel::<()>();
    let held = Mutex::new(held);
    let mut setup = profile.setup(&Arc::default());
    setup.prepare = Box::new(move |_, _, _, _| {
        validating.lock().unwrap().take().unwrap().send(()).unwrap();
        let _ = held.lock().unwrap().recv_timeout(Duration::from_secs(60));
        Ok(())
    });
    let import = setup.build();
    let session = profile.choose_files(&import).await;
    let running = tokio::spawn({
        let import = import.clone();
        async move { import.import(&session).await }
    });
    begun.await.unwrap();

    assert_eq!(import.activate_waiting().unwrap(), Activation::None);
    assert_eq!(profile.staged().len(), 1);
    import.stop().await;

    // Cleaned up by the time the stop is over, not only once the caller hears of it.
    assert_eq!(profile.staged(), Vec::<String>::new());
    assert!(!profile.manifest().exists());
    assert_eq!(running.await.unwrap(), Err(failed()));
    assert!(profile.is_unchanged());
}

#[tokio::test]
async fn ignores_an_answer_to_the_restart_prompt_that_comes_after_quit_began() {
    let profile = Profile::new();
    let shell = Arc::new(FakeShell::default());
    let import = profile.setup(&shell).build();
    let session = profile.choose_files(&import).await;
    let running = tokio::spawn({
        let import = import.clone();
        async move { import.import(&session).await }
    });
    shell.asked.notified().await;

    import.stop().await;
    let answer = shell.held.lock().unwrap().take().unwrap();
    answer(Ok(true));

    assert_eq!(running.await.unwrap(), Ok(()));
    assert_eq!(shell.restarts(), (0, 0));
    assert!(profile.manifest().exists());
}

#[tokio::test]
async fn a_second_import_takes_the_place_of_the_one_that_waits() {
    let profile = Profile::new();
    profile.stage().await;
    let first = profile.staged();
    fs::write(&profile.source, "second database").unwrap();

    let import = profile.stage().await;

    assert_eq!(profile.staged().len(), 2);
    assert!(profile.staged().iter().all(|name| !first.contains(name)));
    assert_eq!(import.activate_waiting().unwrap(), Activation::Activated);
    assert_eq!(profile.read("app.sqlite"), "second database");
}

/// Dates the file as Linux does, whose clock for files stands still for some milliseconds at a time.
fn write_in_ticks(path: &Path, contents: &str) {
    const TICK: u128 = 10;

    fs::write(path, contents).unwrap();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let tick = Duration::from_millis(u64::try_from(now.as_millis() / TICK * TICK).unwrap());
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(UNIX_EPOCH + tick).unwrap();
}

/// The app the database comes from may still be running. A file from before a write and a log from
/// after it make a database that opens and is broken.
#[tokio::test]
async fn copies_again_a_database_that_changed_while_it_was_copied() {
    for (writes, imported) in [(1, Ok(())), (usize::MAX, Err(failed()))] {
        let profile = Profile::new();
        let (source, log) = (profile.source.clone(), profile.path("source.sqlite-wal"));
        fs::write(&log, "log 0").unwrap();
        let written = AtomicUsize::new(0);
        let probe = Probe::disturbed(profile.folder.path(), move |from| {
            if from == source && written.load(Ordering::SeqCst) < writes {
                let count = written.fetch_add(1, Ordering::SeqCst) + 1;
                write_in_ticks(&source, &format!("imported database {count}"));
                write_in_ticks(&log, &format!("log {count}, longer"));
            }
        });
        let copied = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&copied);
        let mut setup = profile.setup(&FakeShell::answering(false));
        setup.files = probe.files();
        setup.prepare = Box::new(move |staged, _, _, _| {
            for suffix in ["", "-wal"] {
                let contents = fs::read_to_string(with_suffix(staged, suffix)).unwrap();
                seen.lock().unwrap().push(contents);
            }
            Ok(())
        });
        let import = setup.build();
        let session = profile.choose_files(&import).await;

        assert_eq!(import.import(&session).await, imported);

        if imported.is_ok() {
            let copied = copied.lock().unwrap();
            assert_eq!(*copied, ["imported database 1", "log 1, longer"]);
        } else {
            assert!(copied.lock().unwrap().is_empty());
            assert_eq!(profile.staged(), Vec::<String>::new());
        }
    }
}
