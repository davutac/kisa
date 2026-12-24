//! Ending a child together with everything it started.
//!
//! The tools are often a small wrapper around the real program, so ending only the child would
//! leave the program running. Each child leads a process group of its own, and signals go to the
//! whole group.

use std::process::{Command, Stdio};

#[derive(Clone, Copy)]
pub(super) enum Signal {
    /// Asks: a tool may tidy up first.
    Terminate,
    /// Does not ask.
    Kill,
}

/// The processes to end with a child. Dropping it kills them, which covers a runtime that is torn
/// down before [`Group::ended`] was reached.
pub(super) struct Group {
    /// The child's number. `None` once nothing is left to end.
    child: Option<u32>,
    with_all_it_started: bool,
}

impl Group {
    /// The group that `child` leads.
    pub fn led_by(child: Option<u32>) -> Self {
        Self {
            child,
            with_all_it_started: true,
        }
    }

    /// Only the child, for one that leaves something running on purpose.
    pub fn only(child: Option<u32>) -> Self {
        Self {
            child,
            with_all_it_started: false,
        }
    }

    /// The child is gone and its number may be given to another process.
    pub fn ended(mut self) {
        self.child = None;
    }

    pub fn signal(&self, signal: Signal) {
        let Some(child) = self.child else { return };

        // It fails when nothing is left to signal, which is what was wanted.
        let _ = command(child, self.with_all_it_started, signal)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

// Both are programs and not system calls because this workspace forbids unsafe code. They take a
// few milliseconds and run once or twice in the life of a child.
#[cfg(not(windows))]
fn command(child: u32, with_all_it_started: bool, signal: Signal) -> Command {
    let name = match signal {
        Signal::Terminate => "TERM",
        Signal::Kill => "KILL",
    };
    // A negative number names a group.
    let target = if with_all_it_started {
        format!("-{child}")
    } else {
        child.to_string()
    };
    let mut kill = Command::new("/bin/kill");
    kill.args(["-s", name, "--", &target]);

    kill
}

/// Windows has no groups. `taskkill` follows who started whom, which works only while the child
/// is there. It can only ask programs that have a window, so asking is left out by those without.
#[cfg(windows)]
fn command(child: u32, with_all_it_started: bool, signal: Signal) -> Command {
    use std::os::windows::process::CommandExt;

    let system = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let program = std::path::Path::new(&system).join(r"System32\taskkill.exe");
    let mut kill = Command::new(program);
    kill.args(["/PID", &child.to_string()])
        .creation_flags(super::CREATE_NO_WINDOW);
    if with_all_it_started {
        kill.arg("/T");
    }
    if matches!(signal, Signal::Kill) {
        kill.arg("/F");
    }

    kill
}

impl Drop for Group {
    fn drop(&mut self) {
        self.signal(Signal::Kill);
    }
}
