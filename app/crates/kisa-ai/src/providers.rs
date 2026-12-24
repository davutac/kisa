//! The three tools: what each can do, and how each is asked.

mod claude;
mod claude_models;
mod codex;
mod opencode;
mod opencode_catalog;
mod opencode_service;

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use kisa_contracts::{AiAuthentication, AiProvider, AiProviderStatus, Reply, UserError};
use regex::Regex;
use tempfile::TempDir;

use crate::diagnostics::Diagnostics;
use crate::process::{ToolCommand, ToolError, ToolOutput, Tools};

const GENERATION_TIMEOUT: Duration = Duration::from_secs(180);
const PROBE_TIMEOUT: Duration = Duration::from_secs(15);

pub(crate) struct Providers {
    pub tools: Tools,
    pub diagnostics: Diagnostics,
    /// Codex is told which program asks.
    pub app_version: String,
}

impl Providers {
    /// In the order lists show them.
    pub async fn statuses(&self) -> Vec<AiProviderStatus> {
        let (codex, claude, opencode) = tokio::join!(
            self.codex_status(),
            self.claude_status(),
            self.opencode_status()
        );
        vec![codex, claude, opencode]
    }

    /// Asks a tool something quick; `None` when it cannot be run or does not end well.
    async fn probe(&self, command: ToolCommand<'_>) -> Option<ToolOutput> {
        self.tools
            .run(command)
            .await
            .ok()
            .filter(|output| output.exit_code == 0)
    }

    /// The outer `None` means the tool cannot be run, the inner that its version is unreadable.
    async fn version_of(&self, program: &str) -> Option<Option<String>> {
        let output = self
            .probe(ToolCommand::new(program, ["--version"], PROBE_TIMEOUT))
            .await?;
        Some(parse_version(&format!(
            "{}\n{}",
            output.stdout, output.stderr
        )))
    }

    fn command_failure(&self, provider: AiProvider, error: ToolError) -> UserError {
        self.diagnostics.command_failed(provider.as_str(), error);

        match error {
            ToolError::NotInstalled => UserError::new(format!(
                "{} CLI is not installed or is not on PATH",
                match provider {
                    AiProvider::Codex => "Codex",
                    AiProvider::Claude => "Claude Code",
                    AiProvider::Opencode => "OpenCode",
                }
            )),
            ToolError::TimedOut => {
                UserError::new(format!("{} AI request timed out", provider.as_str()))
            }
            ToolError::Failed | ToolError::OutputLimit => {
                UserError::new(format!("{} AI request failed", provider.as_str()))
            }
        }
    }
}

/// An empty folder to run a tool in, readable by the user only and deleted when dropped.
fn temporary_folder() -> Reply<Arc<TempDir>> {
    tempfile::Builder::new()
        .prefix("kisa-ai-")
        .tempdir()
        .map(Arc::new)
        .map_err(|_| "Could not prepare the AI request".into())
}

fn parse_version(output: &str) -> Option<String> {
    static VERSION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?-u:\b)v?([0-9]+\.[0-9]+\.[0-9]+)(?-u:\b)").expect("a fixed pattern compiles")
    });

    VERSION.captures(output).map(|found| found[1].to_owned())
}

/// What is said of a tool that could not be asked anything.
fn not_installed(provider: AiProvider, error: &str) -> AiProviderStatus {
    AiProviderStatus {
        auth_email: None,
        auth_label: None,
        authentication: AiAuthentication::Unknown,
        error: Some(error.to_owned()),
        installed: false,
        message: None,
        models: Vec::new(),
        provider,
        version: None,
    }
}
