//! The mail engine's rules and ports. No sockets, no SQLite, no Rune.
//!
//! The ports are traits so that demo mode and tests can choose their adapters at run time:
//! [`ImapConnector`](session::ImapConnector) and [`ImapSession`](session::ImapSession) for
//! reading, [`SmtpTransport`](smtp::SmtpTransport) and [`SmtpSignIn`](smtp::SmtpSignIn) for
//! sending, [`MailStore`](store::MailStore) for the cache.

use std::pin::Pin;

pub mod attachments;
pub mod dialects;
pub mod errors;
pub mod headers;
pub mod ids;
pub mod labels;
pub mod listing;
pub mod mime_structure;
pub mod mutations;
pub mod session;
pub mod smtp;
pub mod store;
pub mod sync;
pub mod text_decoding;
pub mod watch;

pub use errors::MailError;

/// A port's answer. Boxed so the ports can be trait objects, and `Send` so work can move between
/// the runtime's threads.
pub type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
