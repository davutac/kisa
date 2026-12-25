//! A folder of scripts named like the real tools.

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;

use kisa_ai::{AiOptions, ToolEnvironment};
use tempfile::TempDir;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

/// Every script writes what it was started with into the home folder, under its own name. One that
/// is asked for its settings, as Codex is before it writes, tells those of the file `settings`.
const PRELUDE: &str = r#"#!/bin/sh
PATH=/usr/bin:/bin
me="$HOME/$(basename "$0")"
if [ "$1" = app-server ]; then
  read -r _ && echo '{"id":1,"result":{}}'
  read -r _ && read -r _
  printf '{"id":2,"result":{"config":%s}}\n' "$(cat "$HOME/settings" 2>/dev/null || echo '{}')"
  exit
fi
printf '%s\0' "$@" > "$me.args"
pwd -P > "$me.cwd"
env > "$me.env"
"#;

/// Answers with the file `answer`, as `codex exec` does.
pub const CODEX_WRITES: &str = r#"
cat > "$me.stdin"
cp schema.json "$me.schema"
while [ "$1" != --output-last-message ]; do shift; done
cp "$HOME/answer" "$2"
"#;

/// Answers with the file `answer`, as `claude --print` does.
pub const CLAUDE_WRITES: &str = r#"
cat > "$me.stdin"
printf '{"type":"result","structured_output":%s}' "$(cat "$HOME/answer")"
"#;

/// Starts a child that does not end when asked to, then waits for it. Both hold the pipe `alive`.
pub const NEVER_ENDS: &str = r#"
exec 9> "$HOME/alive"
(trap '' TERM; exec sleep 600) &
echo started >&9
wait
"#;

pub struct Toolbox {
    folder: TempDir,
}

impl Toolbox {
    pub fn new() -> Self {
        let folder = tempfile::tempdir().expect("a temporary folder");
        fs::create_dir(folder.path().join("bin")).expect("a folder for scripts");
        let toolbox = Self { folder };
        // A login shell that only knows this toolbox.
        toolbox.install(
            "shell",
            "printf '%s\\n' __KISA_AI_PATH_START__ \"$HOME/bin\" __KISA_AI_PATH_END__",
        );
        toolbox
    }

    pub fn install(&self, tool: &str, script: &str) {
        let path = self.path("bin").join(tool);
        fs::write(&path, format!("{PRELUDE}{script}")).expect("writes the script");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).expect("makes it a program");
    }

    pub fn answer(&self, answer: &str) {
        fs::write(self.path("answer"), answer).expect("writes the answer");
    }

    /// What Codex says its user's settings are. None by default.
    pub fn settings(&self, settings: &serde_json::Value) {
        fs::write(self.path("settings"), settings.to_string()).expect("writes the settings");
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    /// `None` when no script wrote it.
    pub fn read(&self, name: &str) -> Option<String> {
        fs::read_to_string(self.path(name)).ok()
    }

    pub fn args(&self, tool: &str) -> Vec<String> {
        let args = self.read(&format!("{tool}.args")).expect("the tool ran");
        args.split_terminator('\0').map(str::to_owned).collect()
    }

    pub fn options(&self) -> AiOptions {
        let home = OsString::from(self.folder.path());
        AiOptions {
            app_version: "0.2.4".into(),
            is_development: true,
            environment: ToolEnvironment::from_vars([
                ("HOME".into(), home),
                ("PATH".into(), self.path("bin").into()),
                ("SHELL".into(), self.path("bin/shell").into()),
                ("DEBUG".into(), "1".into()),
            ]),
        }
    }

    /// Watches the processes of [`NEVER_ENDS`]: the first tells that they run, the second ends
    /// when the last of them has.
    pub fn watch(&self) -> (oneshot::Receiver<()>, JoinHandle<()>) {
        use std::io::{BufRead, BufReader, Read};

        let pipe = self.path("alive");
        let made = Command::new("/usr/bin/mkfifo").arg(&pipe).status();
        assert!(made.expect("mkfifo runs").success());
        let (started, has_started) = oneshot::channel();
        let ended = tokio::task::spawn_blocking(move || {
            let mut pipe = BufReader::new(fs::File::open(pipe).expect("opens"));
            pipe.read_line(&mut String::new()).expect("reads");
            let _ = started.send(());
            pipe.read_to_end(&mut Vec::new()).expect("reads");
        });
        (has_started, ended)
    }
}
