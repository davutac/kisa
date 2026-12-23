//! How a command fails, before it is known which account and mailbox it was for.

use std::sync::LazyLock;
use std::time::Duration;

use kisa_mail::errors::MailError;
use kisa_mail::ids::AccountId;
use regex::Regex;

use crate::command::Unwritable;
use crate::framing::TooLarge;
use crate::response::{Reply, Status};
use crate::wire::Unreadable;

/// What servers answer when an account asks too much of them, in a code or in words.
static THROTTLED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:THROTTLED|too many simultaneous connections|bandwidth limit|OVERQUOTA|LIMIT)\b",
    )
    .expect("the pattern for throttling compiles")
});

/// Microsoft 365: "Request is throttled. Suggested Backoff Time: 299961 milliseconds".
static BACKOFF: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)Backoff Time[:=\s]+(\d{1,12})").expect("the pattern for a back-off compiles")
});

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    /// The server refused the account's credentials.
    SignIn,
    Throttled {
        retry_after: Option<Duration>,
    },
    /// The mailbox the command is about is not there.
    MailboxMissing,
    /// The connection could not be made, broke, or fell silent.
    Lost,
    /// The server answered `NO` or `BAD`, or Kisa already knows that it would.
    Refused(Refusal),
    /// The server sent something that cannot be read.
    Unreadable,
}

/// What of a refusal decides how it is handled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    No,
    /// The server does not know the command, or not in this place.
    Bad,
    AlreadyExists,
    /// Microsoft Exchange answered for the messages that are still there.
    SomeGone,
    /// Microsoft Exchange signed the account in and then has no mailbox for it.
    NotConnected,
}

impl Failure {
    /// Sorts a reply that is not `OK`.
    pub fn from_reply(reply: &Reply<'_>) -> Self {
        let code = reply.code.map(|code| String::from_utf8_lossy(code.name));

        if THROTTLED.is_match(&reply.text)
            || code.as_deref().is_some_and(|code| THROTTLED.is_match(code))
        {
            let backoff = BACKOFF
                .captures(&reply.text)
                .and_then(|found| found[1].parse().ok());

            return Self::Throttled {
                retry_after: backoff.map(Duration::from_millis),
            };
        }

        Self::Refused(match reply.status {
            Status::Bad
                if reply
                    .text
                    .contains("User is authenticated but not connected") =>
            {
                Refusal::NotConnected
            }
            _ if reply.code.is_some_and(|code| code.is("ALREADYEXISTS")) => Refusal::AlreadyExists,
            _ if reply
                .text
                .contains("Some of the requested messages no longer exist") =>
            {
                Refusal::SomeGone
            }
            Status::Bad => Refusal::Bad,
            _ => Refusal::No,
        })
    }

    /// In Kisa's own words. What the server said is not in them.
    pub fn into_mail_error(self, account_id: &AccountId, path: Option<&str>) -> MailError {
        let account_id = account_id.clone();

        match (self, path) {
            (Self::SignIn, _) => MailError::Auth {
                account_id,
                message: "The mail server refused the account's sign-in".into(),
            },
            (Self::Throttled { retry_after }, _) => MailError::Throttled {
                account_id,
                message: "The mail server asked Kisa to slow down".into(),
                retry_after,
            },
            (Self::MailboxMissing, Some(path)) => MailError::MailboxMissing {
                account_id,
                path: path.into(),
            },
            (Self::Lost, _) => MailError::Connection {
                account_id,
                message: "The connection to the mail server failed".into(),
            },
            (Self::Refused(_) | Self::MailboxMissing, _) => MailError::Protocol {
                account_id,
                message: "The mail server refused a command".into(),
            },
            (Self::Unreadable, _) => MailError::Protocol {
                account_id,
                message: "The mail server sent a response Kisa could not read".into(),
            },
        }
    }
}

impl From<TooLarge> for Failure {
    fn from(_: TooLarge) -> Self {
        Self::Unreadable
    }
}

/// Nothing was sent, since the server could only have refused it.
impl From<Unwritable> for Failure {
    fn from(_: Unwritable) -> Self {
        Self::Refused(Refusal::Bad)
    }
}

impl From<Unreadable> for Failure {
    fn from(_: Unreadable) -> Self {
        Self::Unreadable
    }
}
