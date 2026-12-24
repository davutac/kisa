//! Why a connection could not be made.

use std::error::Error;
use std::io;

use rustls::CertificateError;

/// Every kind but a certificate problem may be passing. None of them says anything about the
/// account's sign-in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ConnectError {
    #[error("the server's name is not a valid one")]
    InvalidName,
    #[error("the server's name could not be looked up")]
    Dns,
    #[error("the server could not be reached")]
    Unreachable,
    #[error("the server took too long to answer")]
    TimedOut,
    #[error("the server closed the connection")]
    Closed,
    #[error("the server's certificate was refused: {0}")]
    Certificate(CertificateProblem),
    /// The two sides found no TLS version or cipher in common, or the server does not speak TLS
    /// on this port.
    #[error("a secure connection could not be set up")]
    Tls,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CertificateProblem {
    #[error("it has expired")]
    Expired,
    #[error("it is not valid yet")]
    NotYetValid,
    #[error("it belongs to another server")]
    WrongName,
    #[error("its issuer is not trusted")]
    Untrusted,
    #[error("it was revoked")]
    Revoked,
    #[error("it is not usable")]
    Other,
}

impl ConnectError {
    /// Sorts a failed handshake.
    pub(crate) fn from_handshake(error: &io::Error) -> Self {
        match tls_error_in(error) {
            Some(tls) => Self::from_tls(tls),
            None => Self::Closed,
        }
    }

    pub(crate) fn from_tls(error: &rustls::Error) -> Self {
        match error {
            rustls::Error::InvalidCertificate(problem) => {
                Self::Certificate(CertificateProblem::from_rustls(problem))
            }
            rustls::Error::NoCertificatesPresented => Self::Certificate(CertificateProblem::Other),
            _ => Self::Tls,
        }
    }
}

impl CertificateProblem {
    fn from_rustls(problem: &CertificateError) -> Self {
        match problem {
            CertificateError::Expired | CertificateError::ExpiredContext { .. } => Self::Expired,
            CertificateError::NotValidYet | CertificateError::NotValidYetContext { .. } => {
                Self::NotYetValid
            }
            CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => {
                Self::WrongName
            }
            CertificateError::UnknownIssuer => Self::Untrusted,
            CertificateError::Revoked => Self::Revoked,
            _ => Self::Other,
        }
    }
}

/// Finds the TLS library's own error below the I/O and HTTP errors wrapped around it.
pub(crate) fn tls_error_in<'a>(error: &'a (dyn Error + 'static)) -> Option<&'a rustls::Error> {
    let mut current = Some(error);
    while let Some(error) = current {
        if let Some(tls) = error.downcast_ref::<rustls::Error>() {
            return Some(tls);
        }
        // `io::Error::source` skips the error it wraps and answers with that error's source.
        current = match error
            .downcast_ref::<io::Error>()
            .and_then(io::Error::get_ref)
        {
            Some(inner) => Some(inner),
            None => error.source(),
        };
    }
    None
}
