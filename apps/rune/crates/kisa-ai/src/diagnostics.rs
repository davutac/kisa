//! What a developer sees when a tool fails. Prompts, mail and results never get here.

use std::sync::LazyLock;

use kisa_contracts::UserError;
use regex::Regex;

use crate::process::ToolError;

/// Off outside development, where nothing about a tool's failure is logged.
#[derive(Clone, Copy)]
pub(crate) struct Diagnostics {
    pub enabled: bool,
}

impl Diagnostics {
    pub fn operation_failed(self, operation: &str, error: &UserError) {
        if self.enabled {
            tracing::error!(operation, reason = error.message(), "AI operation failed");
        }
    }

    pub fn command_failed(self, provider: &str, error: ToolError) {
        if self.enabled {
            tracing::error!(provider, reason = %error, "AI command failed");
        }
    }

    pub fn command_exited(self, operation: &str, exit_code: i32, stderr: &str) {
        if self.enabled {
            let error = CommandError::in_stderr(stderr);
            tracing::error!(
                operation,
                exit_code,
                code = error.code,
                message = error.message,
                parameter = error.parameter,
                status = error.status,
                "AI command exited"
            );
        }
    }
}

const NOT_REPORTED: &str = "[not reported]";

/// The provider's own account of what went wrong.
#[derive(Debug, PartialEq, Eq)]
struct CommandError<'a> {
    code: &'a str,
    message: &'a str,
    parameter: &'a str,
    status: &'a str,
}

impl<'a> CommandError<'a> {
    /// Reads the last line that starts with `ERROR:` and what follows it. Before it a tool may
    /// have echoed the prompt. Mail in the prompt is JSON on one line, so it cannot start a line
    /// and pass itself off as the error.
    fn in_stderr(stderr: &'a str) -> Self {
        static ERROR: LazyLock<Regex> = LazyLock::new(|| pattern("(?m)^ERROR:"));
        static CODE: LazyLock<Regex> =
            LazyLock::new(|| pattern(r#""code"\s*:\s*"([^"\r\n]{1,200})""#));
        static MESSAGE: LazyLock<Regex> =
            LazyLock::new(|| pattern(r#""message"\s*:\s*"([^"\r\n]{1,1000})""#));
        static PARAMETER: LazyLock<Regex> =
            LazyLock::new(|| pattern(r#""param"\s*:\s*"([^"\r\n]{1,200})""#));
        static STATUS: LazyLock<Regex> = LazyLock::new(|| pattern(r#""status"\s*:\s*([0-9]{3})"#));

        let report = ERROR
            .find_iter(stderr)
            .last()
            .map_or("", |marker| &stderr[marker.start()..]);
        let field = |pattern: &Regex| {
            pattern
                .captures(report)
                .and_then(|found| found.get(1))
                .map_or(NOT_REPORTED, |value| value.as_str())
        };

        Self {
            code: field(&CODE),
            message: field(&MESSAGE),
            parameter: field(&PARAMETER),
            status: field(&STATUS),
        }
    }
}

fn pattern(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a fixed pattern compiles")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_provider_error_is_reported_without_the_echoed_prompt() {
        let stderr = concat!(
            "user\n",
            r#"{"code":"private","message":"private email content"}"#,
            "\n",
            r#"ERROR: {"error":{"code":"invalid_json_schema","message":"allOf is not permitted","param":"text.format.schema"},"status":400}"#,
        );

        assert_eq!(
            CommandError::in_stderr(stderr),
            CommandError {
                code: "invalid_json_schema",
                message: "allOf is not permitted",
                parameter: "text.format.schema",
                status: "400",
            }
        );
    }

    #[test]
    fn mail_cannot_pass_itself_off_as_the_error() {
        let stderr = r#"user
{"body":"ERROR: {\"message\":\"x\"} ERROR: {"message":"private email content"}}
exited"#;

        assert_eq!(
            CommandError::in_stderr(stderr),
            CommandError {
                code: NOT_REPORTED,
                message: NOT_REPORTED,
                parameter: NOT_REPORTED,
                status: NOT_REPORTED,
            }
        );
    }
}
