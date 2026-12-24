//! Runs the tools as child processes.
//!
//! A task of its own owns each child from start to end, so that a child ends when whoever wanted
//! it stops waiting, when it takes too long or prints too much, and when Kisa quits, whatever
//! else is going on. [`Tools::shut_down`] returns once none is left.

mod group;

use std::io::{ErrorKind, IsTerminal};
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::Value;
use tempfile::TempDir;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command};
use tokio::sync::{OnceCell, oneshot};
use tokio::time::{sleep, timeout};
use tokio_util::sync::{CancellationToken, DropGuard};
use tokio_util::task::TaskTracker;

use crate::environment::{ToolEnvironment, Variables};
use group::{Group, Signal};

const MAX_OUTPUT_BYTES: usize = 1024 * 1024;
/// How long a tool may take to end once asked to.
const GRACE: Duration = Duration::from_secs(2);

const LOGIN_SHELL_TIMEOUT: Duration = Duration::from_secs(5);
const PATH_START: &str = "__KISA_AI_PATH_START__";
const PATH_END: &str = "__KISA_AI_PATH_END__";
const DEFAULT_SHELL: &str = if cfg!(target_os = "macos") {
    "/bin/zsh"
} else {
    "/bin/bash"
};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ToolError {
    #[error("the tool could not be run")]
    Failed,
    #[error("the tool is not installed")]
    NotInstalled,
    #[error("the tool printed more than allowed")]
    OutputLimit,
    #[error("the tool took too long")]
    TimedOut,
}

/// What a tool printed. It may quote mail, so there is no `Debug`.
pub(crate) struct ToolOutput {
    pub exit_code: i32,
    pub stderr: String,
    pub stdout: String,
}

pub(crate) struct ToolCommand<'a> {
    program: &'a str,
    args: Vec<&'a str>,
    /// `None` runs it in Kisa's own folder.
    folder: Option<Arc<TempDir>>,
    input: &'a str,
    timeout: Duration,
    set: &'a [(&'a str, &'a str)],
    unset: &'a [&'a str],
    own_group: bool,
}

impl<'a> ToolCommand<'a> {
    pub fn new(program: &'a str, args: impl Into<Vec<&'a str>>, timeout: Duration) -> Self {
        Self {
            program,
            args: args.into(),
            folder: None,
            input: "",
            timeout,
            set: &[],
            unset: &[],
            own_group: true,
        }
    }

    /// Runs it in a temporary folder, which is deleted only after the process is gone.
    pub fn inside(mut self, folder: &Arc<TempDir>) -> Self {
        self.folder = Some(folder.clone());
        self
    }

    pub fn input(mut self, input: &'a str) -> Self {
        self.input = input;
        self
    }

    pub fn variables(mut self, set: &'a [(&'a str, &'a str)], unset: &'a [&'a str]) -> Self {
        self.set = set;
        self.unset = unset;
        self
    }

    /// Ends only the process itself, never what it started.
    pub fn leaving_children(mut self) -> Self {
        self.own_group = false;
        self
    }
}

#[derive(Clone)]
pub(crate) struct Tools(Arc<Shared>);

struct Shared {
    environment: ToolEnvironment,
    /// With the login shell's `PATH`, asked for once.
    variables: OnceCell<Variables>,
    tasks: TaskTracker,
    quitting: CancellationToken,
}

/// A child that runs. Dropping it ends the child.
struct Running {
    stdin: ChildStdin,
    stdout: ChildStdout,
    stderr: Option<ChildStderr>,
    exit_code: oneshot::Receiver<i32>,
    _stop: DropGuard,
}

impl Tools {
    pub fn new(environment: ToolEnvironment) -> Self {
        Self(Arc::new(Shared {
            environment,
            variables: OnceCell::new(),
            tasks: TaskTracker::new(),
            quitting: CancellationToken::new(),
        }))
    }

    /// Runs a tool to its end. Any exit code is an answer.
    pub async fn run(&self, command: ToolCommand<'_>) -> Result<ToolOutput, ToolError> {
        self.run_with(self.variables().await, command).await
    }

    /// Starts a tool that is talked to line by line.
    pub async fn converse(
        &self,
        command: ToolCommand<'_>,
        max_line_bytes: usize,
    ) -> Result<Conversation, ToolError> {
        let running = self.start(self.variables().await, &command, Stdio::null())?;

        Ok(Conversation {
            stdin: running.stdin,
            stdout: BufReader::new(running.stdout),
            max_line_bytes,
            _stop: running._stop,
        })
    }

    pub async fn variables(&self) -> &Variables {
        self.0
            .variables
            .get_or_init(|| async {
                let login_path = if cfg!(windows) {
                    self.0.environment.usual_folders()
                } else {
                    self.login_shell_path().await
                };
                self.0.environment.with_login_path(login_path.as_deref())
            })
            .await
    }

    /// Runs `work` even if nobody waits for it, but not past quitting.
    pub fn in_background(&self, work: impl Future<Output = ()> + Send + 'static) {
        let quitting = self.0.quitting.clone();

        self.0
            .tasks
            .spawn(async move { quitting.run_until_cancelled(work).await });
    }

    /// `None` when Kisa quits first, even if `work` just failed because of that.
    pub async fn unless_quitting<T>(&self, work: impl Future<Output = T>) -> Option<T> {
        tokio::select! {
            biased;
            () = self.0.quitting.cancelled() => None,
            result = work => Some(result),
        }
    }

    /// Kills every child and all it started, and starts no more.
    pub async fn shut_down(&self) {
        self.0.quitting.cancel();
        self.0.tasks.close();
        self.0.tasks.wait().await;
    }

    async fn login_shell_path(&self) -> Option<String> {
        let variables = self.0.environment.inherited();
        let shell = variables
            .get("SHELL")
            .and_then(|shell| shell.to_str())
            .unwrap_or(DEFAULT_SHELL);
        let script = format!(
            "printf '%s\\n' '{PATH_START}'; printenv PATH || true; printf '%s\\n' '{PATH_END}'"
        );
        let mut command = ToolCommand::new(shell, ["-ilc", &script], LOGIN_SHELL_TIMEOUT);

        // On a terminal an interactive shell outside the terminal's group waits forever to be
        // let in. Kisa has a terminal only when a developer starts it from one.
        if std::io::stdin().is_terminal() {
            command = command.leaving_children();
        }

        let output = self.run_with(&variables, command).await.ok()?;
        let (_, rest) = output.stdout.split_once(PATH_START)?;
        let (path, _) = rest.split_once(PATH_END)?;
        let path = path.trim();

        (output.exit_code == 0 && !path.is_empty()).then(|| path.to_owned())
    }

    async fn run_with(
        &self,
        variables: &Variables,
        command: ToolCommand<'_>,
    ) -> Result<ToolOutput, ToolError> {
        let Running {
            mut stdin,
            stdout,
            stderr,
            exit_code,
            _stop,
        } = self.start(variables, &command, Stdio::piped())?;
        let printed = AtomicUsize::new(0);

        let work = async {
            let write = async {
                // A tool may end without reading its input; its exit code tells why.
                let _ = stdin.write_all(command.input.as_bytes()).await;
                drop(stdin);
                Ok(())
            };
            let ((), stdout, stderr) = tokio::try_join!(
                write,
                read_all(Some(stdout), &printed),
                read_all(stderr, &printed)
            )?;

            Ok(ToolOutput {
                exit_code: exit_code.await.map_err(|_| ToolError::Failed)?,
                stderr,
                stdout,
            })
        };

        timeout(command.timeout, work)
            .await
            .map_err(|_| ToolError::TimedOut)?
    }

    fn start(
        &self,
        variables: &Variables,
        command: &ToolCommand<'_>,
        stderr: Stdio,
    ) -> Result<Running, ToolError> {
        // Held until the child has its task, so that quitting cannot miss it in between.
        let _starting = self.0.tasks.token();

        if self.0.quitting.is_cancelled() {
            return Err(ToolError::Failed);
        }

        let program = variables
            .find(command.program)
            .ok_or(ToolError::NotInstalled)?;
        let mut child = prepare(&program, variables, command)
            .stderr(stderr)
            .spawn()
            .map_err(|error| match error.kind() {
                ErrorKind::NotFound => ToolError::NotInstalled,
                _ => ToolError::Failed,
            })?;
        let group = if command.own_group {
            Group::led_by(child.id())
        } else {
            Group::only(child.id())
        };

        let stdin = child.stdin.take().ok_or(ToolError::Failed)?;
        let stdout = child.stdout.take().ok_or(ToolError::Failed)?;
        let stderr = child.stderr.take();
        let stop = self.0.quitting.child_token();
        let (exited, exit_code) = oneshot::channel();

        self.0.tasks.spawn(supervise(Supervised {
            child,
            group,
            own_group: command.own_group,
            stop: stop.clone(),
            quitting: self.0.quitting.clone(),
            exited,
            folder: command.folder.clone(),
        }));

        Ok(Running {
            stdin,
            stdout,
            stderr,
            exit_code,
            _stop: stop.drop_guard(),
        })
    }
}

fn prepare(program: &Path, variables: &Variables, command: &ToolCommand<'_>) -> Command {
    let mut process = Command::new(program);

    process
        .args(&command.args)
        .env_clear()
        .envs(variables.iter())
        .envs(command.set.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true);

    for name in command.unset {
        process.env_remove(name);
    }
    if let Some(folder) = &command.folder {
        process.current_dir(folder.path());
    }
    #[cfg(unix)]
    if command.own_group {
        process.process_group(0);
    }
    // Or a console window would flash up.
    #[cfg(windows)]
    process.creation_flags(CREATE_NO_WINDOW);

    process
}

struct Supervised {
    child: Child,
    group: Group,
    own_group: bool,
    stop: CancellationToken,
    quitting: CancellationToken,
    exited: oneshot::Sender<i32>,
    /// Kept until the process that may write to it is gone.
    folder: Option<Arc<TempDir>>,
}

async fn supervise(supervised: Supervised) {
    let Supervised {
        mut child,
        group,
        own_group,
        stop,
        quitting,
        exited,
        folder,
    } = supervised;

    tokio::select! {
        status = child.wait() => {
            // What a finished tool left behind has nobody to answer to.
            if own_group {
                group.signal(Signal::Kill);
            }
            group.ended();
            drop(folder);
            let code = status.ok().and_then(|status| status.code()).unwrap_or(1);
            let _ = exited.send(code);
        }
        () = stop.cancelled() => {
            let mut has_ended = false;
            if !quitting.is_cancelled() {
                group.signal(Signal::Terminate);
                tokio::select! {
                    _ = child.wait() => has_ended = true,
                    () = sleep(GRACE) => {}
                    () = quitting.cancelled() => {}
                }
            }
            // The child may have ended when asked while something it started did not.
            if own_group || !has_ended {
                group.signal(Signal::Kill);
            }
            let _ = child.wait().await;
            group.ended();
        }
    }
}

/// Counts what both outputs print together against one limit.
async fn read_all(
    pipe: Option<impl AsyncRead + Unpin>,
    printed: &AtomicUsize,
) -> Result<String, ToolError> {
    let Some(mut pipe) = pipe else {
        return Ok(String::new());
    };
    let mut bytes = Vec::new();

    loop {
        let read = pipe
            .read_buf(&mut bytes)
            .await
            .map_err(|_| ToolError::Failed)?;

        if read == 0 {
            return Ok(String::from_utf8_lossy(&bytes).into_owned());
        }
        if printed.fetch_add(read, Ordering::Relaxed) + read > MAX_OUTPUT_BYTES {
            return Err(ToolError::OutputLimit);
        }
    }
}

/// A tool that reads and writes one JSON value a line. Dropping it ends the tool.
pub(crate) struct Conversation {
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    max_line_bytes: usize,
    _stop: DropGuard,
}

impl Conversation {
    /// `None` when the tool no longer listens.
    pub async fn send(&mut self, message: &Value) -> Option<()> {
        self.stdin
            .write_all(format!("{message}\n").as_bytes())
            .await
            .ok()
    }

    /// The next line that is JSON; `None` once the tool is done or a line is too long.
    pub async fn receive(&mut self) -> Option<Value> {
        loop {
            let mut line = Vec::new();
            let read = (&mut self.stdout)
                .take(self.max_line_bytes as u64)
                .read_until(b'\n', &mut line)
                .await
                .ok()?;

            if read == 0 || !line.ends_with(b"\n") {
                return None;
            }
            if let Ok(message) = serde_json::from_slice(&line) {
                return Some(message);
            }
        }
    }
}
