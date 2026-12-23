//! The network, below any protocol: TLS setup, the connection a mail client speaks over, an
//! HTTPS client, a client for HTTP servers on this computer, and DNS TXT records.
//!
//! - [`Tls`]: the one TLS setup. Trusts what the operating system trusts.
//! - [`MailStream`]: a connected mail server, over TLS from the start or after STARTTLS.
//! - [`HttpsClient`]: requests to services on the internet.
//! - [`LoopbackClient`]: requests to a program on this computer, and nowhere else.
//! - [`TxtResolver`]: TXT records, for sender logos (BIMI).
//!
//! Errors here are plain kinds without text from a server, a URL or a request, so any of them
//! may be logged.

mod address;
mod dns;
mod error;
mod https;
mod loopback;
mod mail_stream;
mod request;
mod tls;

#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub use dns::{DnsError, TxtResolver};
pub use error::{CertificateProblem, ConnectError};
pub use https::HttpsClient;
pub use loopback::{LoopbackClient, LoopbackStream};
pub use mail_stream::MailStream;
pub use request::{HttpError, HttpRequest, HttpResponse};
pub use tls::{Tls, TlsSetupError};
