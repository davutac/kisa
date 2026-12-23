//! A power cut at every step of an import and of every start after it, however often it happens.

use std::collections::BTreeSet;
use std::path::Path;

use kisa_contracts::{SealContext, Sealer};

use super::probe::{Node, Probe, Tree};
use super::support::{CURRENT, Profile, imported_key};
use crate::activation::{Activation, activate};

/// Leftovers under a random name that nothing ever reads. Without them, two starts that got
/// equally far leave the same state.
fn without_temporary_files(mut tree: Tree) -> Tree {
    tree.0
        .retain(|path, _| path.extension().is_none_or(|extension| extension != "tmp"));
    tree
}

fn holds_every_original(tree: &Tree) -> bool {
    CURRENT.iter().all(|(name, contents)| {
        tree.0.iter().any(|(path, node)| {
            path.file_name().is_some_and(|found| found == *name)
                && *node == Node::File(contents.as_bytes().to_vec())
        })
    })
}

fn has_current_database(tree: &Tree) -> bool {
    CURRENT
        .iter()
        .all(|(name, contents)| tree.file(name) == Some(contents.as_bytes()))
}

fn has_imported_database(tree: &Tree, sealer: &dyn Sealer) -> bool {
    let key = tree
        .file("app.sqlite.key")
        .and_then(|sealed| sealer.open(SealContext::DatabaseKey, sealed).ok());

    tree.file("app.sqlite") == Some(b"imported database")
        && tree.file("app.sqlite-wal").is_none()
        && key.is_some_and(|key| *key == *imported_key().to_base64().as_bytes())
}

/// Starts the app on every state in `states`, and on every state a power cut during that start
/// can leave, until there are no new ones. Answers how the starts ended.
fn start_from_all(states: BTreeSet<Tree>, sealer: &dyn Sealer) -> BTreeSet<&'static str> {
    let mut seen: BTreeSet<Tree> = states.into_iter().map(without_temporary_files).collect();
    let mut waiting: Vec<Tree> = seen.iter().cloned().collect();
    let mut endings = BTreeSet::new();

    while let Some(state) = waiting.pop() {
        assert!(holds_every_original(&state), "an original is lost");

        let folder = tempfile::tempdir().unwrap();
        state.write(folder.path());
        let probe = Probe::watching(folder.path());
        let database = folder.path().join("app.sqlite");

        let activation = activate(&probe.files(), &database, true).unwrap();

        let after = Tree::read(folder.path());
        assert!(holds_every_original(&after), "an original is lost");
        let is_current = has_current_database(&after);
        assert!(
            is_current || has_imported_database(&after, sealer),
            "{activation:?} left neither database whole"
        );
        assert!(after.file("app.sqlite.pending-import.json").is_none());
        endings.insert(match (activation, is_current) {
            (Activation::Activated, false) => "activated",
            (Activation::None, false) => "already activated",
            (Activation::None, true) => "nothing to do",
            (Activation::Restored, true) => "restored",
            (Activation::Dropped, true) => "dropped",
            (activation, _) => panic!("{activation:?} with the wrong database"),
        });

        for state in probe.states_after_a_power_cut() {
            let state = without_temporary_files(state);

            if seen.insert(state.clone()) {
                waiting.push(state);
            }
        }
    }

    endings
}

fn staged_key(folder: &Path) -> std::path::PathBuf {
    let name = super::support::names_in(folder)
        .into_iter()
        .find(|name| name.contains(".import-") && name.ends_with(".key"))
        .unwrap();
    folder.join(name)
}

#[tokio::test]
async fn an_import_and_its_activation_survive_a_power_cut_at_any_step() {
    let profile = Profile::new();
    let probe = Probe::watching(profile.folder.path());
    let mut setup = profile.setup(&super::support::FakeShell::answering(false));
    setup.files = probe.files();
    let import = setup.build();
    let session = profile.choose_files(&import).await;
    import.import(&session).await.unwrap();

    let endings = start_from_all(probe.states_after_a_power_cut(), &*profile.sealer);

    assert_eq!(
        endings,
        BTreeSet::from(["activated", "already activated", "nothing to do"])
    );
}

#[tokio::test]
async fn undoing_a_swap_that_fails_survives_a_power_cut_at_any_step() {
    let profile = Profile::new();
    profile.stage().await;
    // The database swaps, then the key cannot be copied.
    let key = staged_key(profile.folder.path());
    std::fs::remove_file(&key).unwrap();
    std::fs::create_dir(&key).unwrap();
    let state = Tree::read(profile.folder.path());

    let endings = start_from_all(BTreeSet::from([state]), &*profile.sealer);

    assert_eq!(endings, BTreeSet::from(["nothing to do", "restored"]));
}
