//! Writes small files off the caller's thread, once their contents have settled.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

/// Dragging a divider or a window changes a value many times a second.
const SETTLE: Duration = Duration::from_millis(250);

enum Message {
    Write { path: PathBuf, contents: String },
    Flush(Sender<()>),
}

/// One thread for all the files. Losing a write costs a remembered preference, never mail, so
/// failures are only logged.
#[derive(Clone)]
pub struct FileWriter(Sender<Message>);

impl FileWriter {
    pub fn start() -> io::Result<Self> {
        let (sender, messages) = channel();
        thread::Builder::new()
            .name("kisa-settings-write".into())
            .spawn(move || run(&messages))?;

        Ok(Self(sender))
    }

    /// Replaces the file's contents a moment from now, unless newer contents come first.
    pub fn write(&self, path: impl Into<PathBuf>, contents: String) {
        let path = path.into();
        let _ = self.0.send(Message::Write { path, contents });
    }

    /// Writes what is still waiting, and returns when it is on disk. Quitting calls this.
    pub fn flush(&self) {
        let (reply, done) = channel();

        if self.0.send(Message::Flush(reply)).is_ok() {
            let _ = done.recv();
        }
    }
}

fn run(messages: &Receiver<Message>) {
    let mut waiting: HashMap<PathBuf, (String, Instant)> = HashMap::new();

    loop {
        let message = match waiting.values().map(|(_, due)| *due).min() {
            None => messages.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(due) => messages.recv_timeout(due.saturating_duration_since(Instant::now())),
        };

        match message {
            Ok(Message::Write { path, contents }) => {
                waiting.insert(path, (contents, Instant::now() + SETTLE));
            }
            Ok(Message::Flush(reply)) => {
                write_due(&mut waiting, None);
                let _ = reply.send(());
            }
            Err(RecvTimeoutError::Timeout) => write_due(&mut waiting, Some(Instant::now())),
            Err(RecvTimeoutError::Disconnected) => {
                write_due(&mut waiting, None);
                return;
            }
        }
    }
}

/// Writes the files due by `now`, or all of them.
fn write_due(waiting: &mut HashMap<PathBuf, (String, Instant)>, now: Option<Instant>) {
    waiting.retain(|path, (contents, due)| {
        if now.is_some_and(|now| *due > now) {
            return true;
        }

        if let Err(error) = replace(path, contents) {
            let file = path.file_name().unwrap_or_default();
            tracing::warn!(?file, kind = ?error.kind(), "could not write a settings file");
        }

        false
    });
}

/// A crash leaves either the old file or the new one, never half of one.
fn replace(path: &Path, contents: &str) -> io::Result<()> {
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }

    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let result = fs::write(&temporary, contents).and_then(|()| fs::rename(&temporary, path));

    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }

    result
}

/// As the TypeScript app formats its files.
pub(crate) fn to_file_json(value: &impl serde::Serialize) -> String {
    let mut json =
        serde_json::to_string_pretty(value).expect("settings have text keys and always serialize");
    json.push('\n');
    json
}
