//! The one TLS setup every client in Kisa uses.

use std::fmt;
use std::sync::Arc;

use rustls::crypto::{CryptoProvider, ring};
use rustls::{ClientConfig, RootCertStore};
use rustls_platform_verifier::BuilderVerifierExt;

/// TLS 1.2 or later, with certificates checked by the operating system: its roots, plus what the
/// user or their company added. Cheap to clone; make one at start and share it.
///
/// The cryptography comes from `ring`, given explicitly, so nothing depends on a process-wide
/// default being installed first.
#[derive(Clone)]
pub struct Tls {
    config: Arc<ClientConfig>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the operating system's certificate check is not available")]
pub struct TlsSetupError;

/// rustls marks it deprecated only because `ring` has no post-quantum key exchange. The workspace
/// builds rustls with `ring` alone.
#[expect(deprecated)]
pub(crate) fn crypto() -> Arc<CryptoProvider> {
    Arc::new(ring::default_provider())
}

impl Tls {
    pub fn system() -> Result<Self, TlsSetupError> {
        let config = ClientConfig::builder_with_provider(crypto())
            .with_safe_default_protocol_versions()
            .and_then(BuilderVerifierExt::with_platform_verifier)
            .map_err(|_| TlsSetupError)?
            .with_no_client_auth();
        Ok(Self {
            config: Arc::new(config),
        })
    }

    /// Trusts no server at all, for a client that never uses TLS but cannot be built without it.
    pub(crate) fn trusting_nobody() -> Result<Self, TlsSetupError> {
        let config = ClientConfig::builder_with_provider(crypto())
            .with_safe_default_protocol_versions()
            .map_err(|_| TlsSetupError)?
            .with_root_certificates(RootCertStore::empty())
            .with_no_client_auth();
        Ok(Self {
            config: Arc::new(config),
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn from_config(config: ClientConfig) -> Self {
        Self {
            config: Arc::new(config),
        }
    }

    pub(crate) fn config(&self) -> &Arc<ClientConfig> {
        &self.config
    }
}

impl fmt::Debug for Tls {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tls").finish_non_exhaustive()
    }
}
