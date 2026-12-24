//! What a failure says about the message.

use kisa_mail::errors::MailError;
use kisa_mail::ids::AccountId;

/// Whether the server may have the message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HandOver {
    /// Not a byte of it was sent.
    NotYet,
    /// The server agreed to take it. From here on, only the server's reply tells what became of
    /// it.
    Done,
}

/// How far a session got before it failed, and what the server's last reply was, if it was one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Failure {
    cause: Cause,
    code: Option<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cause {
    /// The server did not accept the credentials.
    SignIn,
    /// The server accepted no recipient.
    Recipients,
    /// The envelope cannot be written, or the server answered it with something unreadable.
    Envelope,
    /// Everything else: the connection, or a server that does not keep to the protocol.
    Connection,
}

impl Failure {
    pub(crate) fn sign_in() -> Self {
        Self::new(Cause::SignIn, None)
    }

    pub(crate) fn recipients(code: Option<u16>) -> Self {
        Self::new(Cause::Recipients, code)
    }

    pub(crate) fn envelope(code: Option<u16>) -> Self {
        Self::new(Cause::Envelope, code)
    }

    /// The server's own words ended the session.
    pub(crate) fn refused(code: Option<u16>) -> Self {
        Self::new(Cause::Connection, code)
    }

    /// The connection ended, or fell silent, without a word.
    pub(crate) fn lost() -> Self {
        Self::new(Cause::Connection, None)
    }

    fn new(cause: Cause, code: Option<u16>) -> Self {
        Self { cause, code }
    }

    /// A server reply decides it: 5xx refused the message, 4xx asked to try later. Without one, a
    /// failure before the hand-over means nothing was sent, and one after it means the message
    /// may have been delivered.
    pub(crate) fn into_error(self, account_id: AccountId, hand_over: HandOver) -> MailError {
        tracing::warn!(cause = ?self.cause, code = self.code, ?hand_over, "SMTP failed");

        if self.cause == Cause::SignIn {
            return MailError::Auth {
                account_id,
                message: "The mail server refused the account's sign-in".into(),
            };
        }
        match (self.code, hand_over, self.cause) {
            (Some(500..), _, cause) => MailError::SendRejected {
                account_id,
                message: if cause == Cause::Recipients {
                    "The mail server refused every recipient".into()
                } else {
                    "The mail server refused this message".into()
                },
            },
            (Some(400..), _, _) => MailError::Throttled {
                account_id,
                message: "The mail server can't take the message right now".into(),
                retry_after: None,
            },
            (_, HandOver::Done, _) => MailError::SendUnknown {
                account_id,
                message: "The connection dropped while sending, so the message may have been \
                          delivered. Check Sent before sending it again."
                    .into(),
            },
            (_, HandOver::NotYet, Cause::Envelope | Cause::Recipients) => MailError::Protocol {
                account_id,
                message: "This message can't be sent as written".into(),
            },
            (_, HandOver::NotYet, _) => MailError::Connection {
                account_id,
                message: "Could not reach the mail server".into(),
            },
        }
    }
}
