//! The SMTP port.

use std::sync::Arc;

use kisa_contracts::{MailServer, redacted_debug};

use crate::Fut;
use crate::errors::MailError;
use crate::ids::AccountId;
use crate::session::ImapAuth;

pub type SmtpServer = MailServer;

/// Asked once the server is ready for the message, right before it is handed over. Whoever sends
/// stores then that it may have been sent. After `false` it is not handed over.
pub type HandOverPermit = Arc<dyn Fn() -> Fut<'static, bool> + Send + Sync>;

pub trait SmtpTransport: Send + Sync {
    /// Hands one message to the server.
    ///
    /// Before the message is handed over, a failure means it was not sent: `Connection` and
    /// `Throttled` are worth retrying, `Auth`, `SendRejected` and `Protocol` are not. Only
    /// `SendUnknown` leaves the outcome open, and nothing may retry it.
    ///
    /// Once started it is not to be cancelled: run it in a task nobody aborts, and have
    /// disconnect and quit wait for it.
    fn send(&self, request: SmtpSendRequest) -> Fut<'_, Result<SmtpSendResult, MailError>>;
}

/// Checks that an outgoing server accepts a sign-in, without sending. Adding an account uses it.
pub trait SmtpSignIn: Send + Sync {
    fn verify(&self, request: SmtpSignInRequest) -> Fut<'_, Result<(), MailError>>;
}

#[derive(Clone)]
pub struct SmtpSendRequest {
    pub account_id: AccountId,
    pub auth: ImapAuth,
    pub envelope: SmtpEnvelope,
    /// The whole message, headers and body. It has no Bcc header.
    pub message: Arc<[u8]>,
    pub permit: HandOverPermit,
    pub server: SmtpServer,
}

redacted_debug!(SmtpSendRequest { account_id, server });

#[derive(Clone, Debug)]
pub struct SmtpSignInRequest {
    pub account_id: AccountId,
    pub auth: ImapAuth,
    pub server: SmtpServer,
}

/// Who the server delivers to, Bcc included.
#[derive(Clone, PartialEq, Eq)]
pub struct SmtpEnvelope {
    pub from: String,
    pub to: Vec<String>,
}

redacted_debug!(SmtpEnvelope {});

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SmtpSendResult {
    /// Recipients the server refused while it accepted the message for others.
    pub refused: Vec<String>,
}
