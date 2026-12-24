//! A disk that stops at a chosen step, and one that remembers every step, to work out what a power
//! cut could have left.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::{fs, io};

use crate::files::{Files, Step};

type AfterCopy = Box<dyn Fn(&Path) + Send + Sync>;

pub struct Probe {
    root: PathBuf,
    stop_at: Option<usize>,
    /// Called after every copy, with the file it was made of.
    after_copy: Option<AfterCopy>,
    inner: Mutex<Inner>,
}

struct Inner {
    steps: usize,
    has_stopped: bool,
    before: Tree,
    events: Vec<Event>,
}

impl Probe {
    /// Performs `steps` steps, then none ever again, as when the process dies: not even those that
    /// clean up. A copy or write it dies in is left half done.
    pub fn stopping_at(root: &Path, steps: usize) -> Arc<Self> {
        Self::new(root, Some(steps), None)
    }

    /// Performs every step and remembers it.
    pub fn watching(root: &Path) -> Arc<Self> {
        Self::new(root, None, None)
    }

    /// Lets something else happen on the disk while files are copied.
    pub fn disturbed(root: &Path, after_copy: impl Fn(&Path) + Send + Sync + 'static) -> Arc<Self> {
        Self::new(root, None, Some(Box::new(after_copy)))
    }

    fn new(root: &Path, stop_at: Option<usize>, after_copy: Option<AfterCopy>) -> Arc<Self> {
        Arc::new(Self {
            root: root.to_owned(),
            stop_at,
            after_copy,
            inner: Mutex::new(Inner {
                steps: 0,
                has_stopped: false,
                before: Tree::read(root),
                events: Vec::new(),
            }),
        })
    }

    pub fn files(self: &Arc<Self>) -> Files {
        Files {
            probe: Some(Arc::clone(self)),
        }
    }

    pub fn has_stopped(&self) -> bool {
        self.inner.lock().unwrap().has_stopped
    }

    pub fn run(&self, step: Step<'_>) -> io::Result<()> {
        let mut inner = self.inner.lock().unwrap();
        let stopped = || io::Error::other("stopped by the test");

        if inner.has_stopped {
            return Err(stopped());
        }

        if self.stop_at == Some(inner.steps) {
            inner.has_stopped = true;
            leave_half_done(step);
            return Err(stopped());
        }

        inner.steps += 1;

        // Whatever appeared without a step was made by SQLite or `kisa-db`, which sync their own.
        let known = inner.tree();
        for (path, node) in Tree::read(&self.root).0 {
            if !known.0.contains_key(&path) {
                inner.events.push(Event::Appeared(path, node));
            }
        }

        // The real sync is slow and tells a test nothing.
        if !matches!(step, Step::Sync(_) | Step::SyncFolder(_)) {
            step.perform()?;
        }

        if let (Some(after_copy), Step::Copy { from, .. }) = (&self.after_copy, step) {
            after_copy(from);
        }

        let event = self.event(step);
        inner.events.extend(event);

        Ok(())
    }

    fn event(&self, step: Step<'_>) -> Option<Event> {
        let name = |path: &Path| path.strip_prefix(&self.root).unwrap().to_owned();

        Some(match step {
            Step::CreateFolder(path) => Event::FolderCreated(name(path)),
            Step::Copy { to: path, .. } | Step::Write { to: path, .. } => {
                Event::Written(name(path), fs::read(path).unwrap())
            }
            Step::Sync(path) => Event::Synced(name(path), fs::read(path).unwrap()),
            Step::SyncFolder(path) => Event::FolderSynced(name(path)),
            Step::Rename { from, to } => Event::Renamed(name(from), name(to)),
            Step::Remove(path) | Step::RemoveEmptyFolder(path) | Step::RemoveFolder(path) => {
                Event::Removed(name(path))
            }
            Step::Restrict { .. } => return None,
        })
    }

    /// The states of the folder that a power cut during the recorded work could have left.
    ///
    /// A name change survives once the folders it was made in were synced. Of the later ones, any
    /// number of the last can be lost, or all of one folder, or any single one. What was written
    /// to a file survives once the file was synced; otherwise half of it can be missing.
    pub fn states_after_a_power_cut(&self) -> BTreeSet<Tree> {
        let inner = self.inner.lock().unwrap();
        let mut states = BTreeSet::new();

        for cut in 0..=inner.events.len() {
            let events = &inner.events[..cut];
            let is_safe = |index: usize| {
                events[index].folders().iter().all(|folder| {
                    events[index..].iter().any(
                        |event| matches!(event, Event::FolderSynced(synced) if synced == folder),
                    )
                })
            };
            let safe: Vec<bool> = (0..cut).map(is_safe).collect();
            let folders: BTreeSet<_> = events.iter().flat_map(Event::folders).collect();

            for is_torn in [false, true] {
                states.insert(inner.replay(cut, is_torn, |_, _| true));

                for reached in (0..cut).filter(|index| !safe[*index]) {
                    states.insert(
                        inner.replay(cut, is_torn, |index, _| safe[index] || index < reached),
                    );
                    states.insert(
                        inner.replay(cut, is_torn, |index, _| safe[index] || index != reached),
                    );
                }

                for folder in &folders {
                    states.insert(inner.replay(cut, is_torn, |index, event| {
                        safe[index] || !event.folders().contains(folder)
                    }));
                }
            }
        }

        states
    }
}

fn leave_half_done(step: Step<'_>) {
    let (contents, to) = match step {
        Step::Copy { from, to } => match fs::read(from) {
            Ok(contents) => (contents, to),
            Err(_) => return,
        },
        Step::Write { to, contents } => (contents.to_vec(), to),
        _ => return,
    };
    fs::write(to, half(&contents)).unwrap();
}

fn half(contents: &[u8]) -> &[u8] {
    &contents[..contents.len() / 2]
}

enum Event {
    Appeared(PathBuf, Node),
    FolderCreated(PathBuf),
    Written(PathBuf, Vec<u8>),
    Synced(PathBuf, Vec<u8>),
    FolderSynced(PathBuf),
    Renamed(PathBuf, PathBuf),
    Removed(PathBuf),
}

impl Event {
    /// The folders whose names it changes.
    fn folders(&self) -> Vec<PathBuf> {
        let folder = |path: &Path| path.parent().unwrap().to_owned();

        match self {
            // Folders above it can be new too, and any of them may be the one that is lost.
            Self::FolderCreated(path) => path.ancestors().skip(1).map(Path::to_owned).collect(),
            Self::Written(path, _) | Self::Removed(path) => vec![folder(path)],
            Self::Renamed(from, to) => vec![folder(from), folder(to)],
            Self::Appeared(..) | Self::Synced(..) | Self::FolderSynced(_) => vec![],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Node {
    Folder,
    File(Vec<u8>),
}

/// A folder's contents by path.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Tree(pub BTreeMap<PathBuf, Node>);

impl Tree {
    pub fn read(root: &Path) -> Self {
        fn add(tree: &mut Tree, root: &Path, folder: &Path) {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                let name = path.strip_prefix(root).unwrap().to_owned();

                if path.is_dir() {
                    tree.0.insert(name, Node::Folder);
                    add(tree, root, &path);
                } else {
                    tree.0.insert(name, Node::File(fs::read(&path).unwrap()));
                }
            }
        }

        let mut tree = Self::default();
        add(&mut tree, root, root);

        tree
    }

    pub fn write(&self, root: &Path) {
        for (path, node) in &self.0 {
            match node {
                Node::Folder => fs::create_dir(root.join(path)).unwrap(),
                Node::File(contents) => fs::write(root.join(path), contents).unwrap(),
            }
        }
    }

    pub fn file(&self, path: impl AsRef<Path>) -> Option<&[u8]> {
        match self.0.get(path.as_ref()) {
            Some(Node::File(contents)) => Some(contents),
            _ => None,
        }
    }
}

impl Inner {
    /// What is on disk now, as the events say.
    fn tree(&self) -> Tree {
        self.replay(self.events.len(), false, |_, _| true)
    }

    /// The tree after those of the first `cut` events that `survives` keeps.
    fn replay(&self, cut: usize, is_torn: bool, survives: impl Fn(usize, &Event) -> bool) -> Tree {
        // Each written file by the number of the event that wrote it, so that it can be followed
        // through renames.
        #[derive(Clone)]
        enum Entry {
            Known(Node),
            Written(usize),
        }

        let events = &self.events[..cut];
        let apply = |keeps: &dyn Fn(usize, &Event) -> bool,
                     synced: &mut BTreeMap<usize, Vec<u8>>| {
            let mut tree: BTreeMap<PathBuf, Entry> = self
                .before
                .0
                .iter()
                .map(|(path, node)| (path.clone(), Entry::Known(node.clone())))
                .collect();

            for (index, event) in events.iter().enumerate() {
                // Writing over a file changes no name, so there is none to lose.
                let is_overwrite =
                    matches!(event, Event::Written(path, _) if tree.contains_key(path));

                if !is_overwrite && !keeps(index, event) {
                    continue;
                }

                let has_folder = |tree: &BTreeMap<PathBuf, Entry>, path: &Path| {
                    let folder = path.parent().unwrap();
                    folder == Path::new("") || tree.contains_key(folder)
                };

                match event {
                    Event::Appeared(path, node) => {
                        tree.insert(path.clone(), Entry::Known(node.clone()));
                    }
                    Event::FolderCreated(path) => {
                        for folder in path.ancestors().filter(|path| *path != Path::new("")) {
                            tree.insert(folder.to_owned(), Entry::Known(Node::Folder));
                        }
                    }
                    Event::Written(path, _) if has_folder(&tree, path) => {
                        tree.insert(path.clone(), Entry::Written(index));
                    }
                    Event::Synced(path, contents) => {
                        if let Some(Entry::Written(id)) = tree.get(path) {
                            synced.insert(*id, contents.clone());
                        }
                    }
                    Event::Renamed(from, to) if has_folder(&tree, to) => {
                        if let Some(entry) = tree.remove(from) {
                            tree.insert(to.clone(), entry);
                        }
                    }
                    Event::Removed(path) => tree.retain(|name, _| !name.starts_with(path)),
                    Event::Written(..) | Event::Renamed(..) | Event::FolderSynced(_) => {}
                }
            }

            tree
        };

        let mut synced = BTreeMap::new();
        apply(&|_, _| true, &mut synced);
        let entries = apply(&survives, &mut BTreeMap::new());

        Tree(
            entries
                .into_iter()
                .map(|(path, entry)| {
                    let node = match entry {
                        Entry::Known(node) => node,
                        Entry::Written(id) => Node::File(match (synced.get(&id), &events[id]) {
                            (Some(contents), _) => contents.clone(),
                            (None, Event::Written(_, contents)) if is_torn => {
                                half(contents).to_vec()
                            }
                            (None, Event::Written(_, contents)) => contents.clone(),
                            _ => unreachable!("only written files are followed"),
                        }),
                    };

                    (path, node)
                })
                .collect(),
        )
    }
}
