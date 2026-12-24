//! The lock on macOS and Linux.
//!
//! In the app's folder are three links. `SingletonLock` points at `<host>-<pid>` and is the lock:
//! making a link fails if there is one. `SingletonSocket` leads to a socket in a private temporary
//! folder, and `SingletonCookie` to a random number that is also beside that socket, so that a link
//! left by an app that is gone cannot lead to somebody else's socket.
//!
//! An app that finds the lock taken sends `START` to the socket and quits when it hears `ACK`. One
//! that finds nobody listening takes the lock over, whatever process it names. So a lock is only as
//! good as the thread that answers here.

use std::fs;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::{DirBuilderExt, symlink};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use uuid::Uuid;

use super::{LockError, PATIENCE};

const LOCK: &str = "SingletonLock";
const SOCKET: &str = "SingletonSocket";
const COOKIE: &str = "SingletonCookie";

const BETWEEN_LOOKS: Duration = Duration::from_millis(100);

/// The other end sends one short message and stops. It gives up on an answer after 20 seconds.
const READ_LIMIT: Duration = Duration::from_secs(5);
const MESSAGE_LIMIT: u64 = 1024 * 1024;

/// What the executables of apps that use this folder are called: the Electron app, that app in
/// development, and this one.
const OUR_EXECUTABLES: [&str; 3] = ["Kisa", "Electron", "kisa-app"];

pub(crate) struct InstanceLock {
    folder: PathBuf,
    /// What the lock points at while it is this one's.
    name: PathBuf,
    socket_folder: PathBuf,
    is_over: Arc<AtomicBool>,
    answering: Option<JoinHandle<()>>,
}

enum Holder {
    Answers,
    /// It runs, and does not answer: it is starting or ending.
    Silent,
    Gone,
}

fn holder(folder: &Path) -> Holder {
    if connect(folder).is_some() {
        return Holder::Answers;
    }

    let pid = fs::read_link(folder.join(LOCK))
        .ok()
        .and_then(|name| name.to_str()?.rsplit_once('-')?.1.parse::<u32>().ok());

    // A lock outlives a crash, and its process's number is given out again. The host's name is not
    // looked at: on macOS it changes with the network.
    match pid {
        Some(pid) if pid != std::process::id() && is_ours(pid) => Holder::Silent,
        _ => Holder::Gone,
    }
}

/// Whether this process is one of Kisa's apps.
fn is_ours(pid: u32) -> bool {
    executable(pid).is_some_and(|path| {
        let name = Path::new(path.trim()).file_name();
        OUR_EXECUTABLES
            .iter()
            .any(|ours| name.is_some_and(|name| name == *ours))
    })
}

#[cfg(target_os = "macos")]
fn executable(pid: u32) -> Option<String> {
    let found = std::process::Command::new("/bin/ps")
        .args(["-o", "comm=", "-p", &pid.to_string()])
        .output()
        .ok()?;

    Some(String::from_utf8_lossy(&found.stdout).into_owned())
}

/// Its name alone, which is cut only after 15 letters.
#[cfg(not(target_os = "macos"))]
fn executable(pid: u32) -> Option<String> {
    fs::read_to_string(format!("/proc/{pid}/comm")).ok()
}

/// Reaches the app that has the folder, if its socket is the one that belongs to the links.
fn connect(folder: &Path) -> Option<UnixStream> {
    let socket = fs::read_link(folder.join(SOCKET)).ok()?;
    let cookie = fs::read_link(folder.join(COOKIE)).ok()?;
    let theirs = fs::read_link(socket.with_file_name(COOKIE)).ok()?;

    (theirs == cookie)
        .then(|| UnixStream::connect(&socket).ok())
        .flatten()
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

impl InstanceLock {
    /// Takes the folder's lock, or finds out that a running app has it. `on_launch` is called on
    /// another thread for each app that was turned away.
    pub fn take(folder: &Path, on_launch: impl Fn() + Send + 'static) -> Result<Self, LockError> {
        let name = PathBuf::from(format!("{}-{}", host_name(), std::process::id()));
        let link = folder.join(LOCK);
        let give_up = Instant::now() + PATIENCE;

        loop {
            match symlink(&name, &link) {
                Ok(()) => break,
                Err(error) if error.kind() != io::ErrorKind::AlreadyExists => {
                    return Err(error.into());
                }
                Err(_) => {}
            }

            match holder(folder) {
                Holder::Answers => return Err(LockError::InUse),
                Holder::Silent if Instant::now() >= give_up => return Err(LockError::InUse),
                Holder::Silent => thread::sleep(BETWEEN_LOOKS),
                Holder::Gone => remove(&link)?,
            }
        }

        // From here dropping it cleans up.
        let mut lock = Self {
            folder: folder.to_owned(),
            name,
            socket_folder: std::env::temp_dir().join(format!("kisa-{}", Uuid::new_v4().simple())),
            is_over: Arc::default(),
            answering: None,
        };
        lock.listen(on_launch)?;

        // An app that started in the moment before anybody listened has taken the lock over.
        if lock.is_held() {
            Ok(lock)
        } else {
            Err(LockError::InUse)
        }
    }

    /// Whether the lock is still this one's.
    pub fn is_held(&self) -> bool {
        fs::read_link(self.folder.join(LOCK)).is_ok_and(|name| name == self.name)
            && self
                .answering
                .as_ref()
                .is_some_and(|thread| !thread.is_finished())
    }

    fn listen(&mut self, on_launch: impl Fn() + Send + 'static) -> io::Result<()> {
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&self.socket_folder)?;
        let socket = self.socket_folder.join(SOCKET);
        let listener = UnixListener::bind(&socket)?;
        let mut cookie = [0; 8];
        getrandom::fill(&mut cookie).map_err(|error| io::Error::other(error.to_string()))?;
        let cookie = u64::from_ne_bytes(cookie).to_string();

        remove(&self.folder.join(SOCKET))?;
        remove(&self.folder.join(COOKIE))?;
        symlink(&cookie, self.socket_folder.join(COOKIE))?;
        symlink(&cookie, self.folder.join(COOKIE))?;
        symlink(&socket, self.folder.join(SOCKET))?;

        let is_over = Arc::clone(&self.is_over);
        self.answering = Some(
            thread::Builder::new()
                .name("kisa-instance-lock".into())
                .spawn(move || {
                    for connection in listener.incoming() {
                        if is_over.load(Ordering::SeqCst) {
                            return;
                        }

                        match connection {
                            Ok(connection) => {
                                if answer(connection).unwrap_or(false) {
                                    on_launch();
                                }
                            }
                            // Such as too many open files. The lock must not end with it.
                            Err(_) => thread::sleep(BETWEEN_LOOKS),
                        }
                    }
                })?,
        );

        Ok(())
    }
}

/// Turns away an app that was started. False for one that only looked whether anybody is here.
fn answer(mut connection: UnixStream) -> io::Result<bool> {
    connection.set_read_timeout(Some(READ_LIMIT))?;
    connection.set_write_timeout(Some(READ_LIMIT))?;
    let mut message = Vec::new();
    (&mut connection)
        .take(MESSAGE_LIMIT)
        .read_to_end(&mut message)?;

    if !message.starts_with(b"START\0") {
        return Ok(false);
    }

    connection.write_all(b"ACK")?;
    connection.shutdown(Shutdown::Write)?;

    Ok(true)
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        let link = self.folder.join(LOCK);

        // The links of an app that took over are that app's.
        if fs::read_link(&link).is_ok_and(|name| name == self.name) {
            let removed = [SOCKET, COOKIE, LOCK].map(|name| remove(&self.folder.join(name)));
            if removed.iter().any(Result::is_err) {
                tracing::warn!("the lock on the shared mailbox could not be removed");
            }
        }

        if let Some(answering) = self.answering.take() {
            self.is_over.store(true, Ordering::SeqCst);
            // Wakes the thread, which waits for a connection. Without one it ends with the app.
            if UnixStream::connect(self.socket_folder.join(SOCKET)).is_ok() {
                let _ = answering.join();
            }
        }

        let _ = fs::remove_dir_all(&self.socket_folder);
    }
}

fn host_name() -> String {
    rustix::system::uname()
        .nodename()
        .to_string_lossy()
        .into_owned()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// What Chromium's `NotifyOtherProcess` does.
    fn launch(folder: &Path) -> String {
        let mut connection = connect(folder).unwrap();
        connection.write_all(b"START\0/\x001\0Kisa").unwrap();
        connection.shutdown(Shutdown::Write).unwrap();
        let mut reply = String::new();
        connection.read_to_string(&mut reply).unwrap();
        reply
    }

    #[test]
    fn a_second_app_is_turned_away_until_the_first_lets_go() {
        let folder = tempfile::tempdir().unwrap();
        let (sender, launches) = mpsc::channel();
        let first = InstanceLock::take(folder.path(), move || sender.send(()).unwrap()).unwrap();

        let second = InstanceLock::take(folder.path(), || {});
        assert!(matches!(second, Err(LockError::InUse)));
        // Looking is no launch, and being looked at does not end the lock.
        assert!(launches.try_recv().is_err());
        assert_eq!(launch(folder.path()), "ACK");
        launches.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(first.is_held());

        drop(first);
        assert_eq!(names(folder.path()), Vec::<String>::new());
        InstanceLock::take(folder.path(), || {}).unwrap();
    }

    #[test]
    fn a_lock_left_by_a_crash_is_taken_over() {
        let folder = tempfile::tempdir().unwrap();
        let gone = tempfile::tempdir().unwrap();
        // The process of that number runs, and is not Kisa.
        symlink("Mac.local-1", folder.path().join(LOCK)).unwrap();
        symlink("7", folder.path().join(COOKIE)).unwrap();
        symlink(gone.path().join(SOCKET), folder.path().join(SOCKET)).unwrap();

        let lock = InstanceLock::take(folder.path(), || {}).unwrap();

        assert!(lock.is_held());
        assert_eq!(launch(folder.path()), "ACK");
    }

    #[test]
    fn a_lock_that_was_taken_over_is_left_to_its_new_owner() {
        let folder = tempfile::tempdir().unwrap();
        let lock = InstanceLock::take(folder.path(), || {}).unwrap();
        fs::remove_file(folder.path().join(LOCK)).unwrap();
        symlink("Mac.local-1", folder.path().join(LOCK)).unwrap();

        assert!(!lock.is_held());
        drop(lock);

        let owner = fs::read_link(folder.path().join(LOCK)).unwrap();
        assert_eq!(owner, Path::new("Mac.local-1"));
    }
}
