//! A certificate authority for loopback TLS servers in tests, so that tests go through the same
//! connection code as the app. The keys are fixed and worthless: nothing outside a test trusts
//! them.

mod certificate;
#[cfg(test)]
pub(crate) mod http;

use std::io;
use std::net::IpAddr;
use std::sync::Arc;

use rustls::crypto::ring;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::sign::SigningKey;
use rustls::{ClientConfig, RootCertStore, ServerConfig};
use tokio::net::TcpStream;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;

use crate::tls::{Tls, crypto};
use certificate::{Subject, issue};

pub struct TestAuthority {
    seed: u8,
}

/// What to make wrong, or not, with a server's certificate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestCertificate {
    Valid,
    Expired,
    NotYetValid,
}

/// The server side of a TLS connection.
#[derive(Clone)]
pub struct TestTlsServer {
    acceptor: TlsAcceptor,
}

impl TestAuthority {
    /// Two authorities with the same seed are the same authority.
    pub fn new(seed: u8) -> Self {
        Self { seed }
    }

    /// Trusts this authority and nothing else.
    pub fn client(&self) -> Tls {
        let mut roots = RootCertStore::empty();
        roots.add(self.root()).expect("the test root is usable");
        let config = ClientConfig::builder_with_provider(crypto())
            .with_safe_default_protocol_versions()
            .expect("ring supports the default TLS versions")
            .with_root_certificates(roots)
            .with_no_client_auth();
        Tls::from_config(config)
    }

    /// A server with a certificate for `host`, a DNS name or an IP address.
    pub fn server(&self, host: &str, certificate: TestCertificate) -> TestTlsServer {
        let subject = match host.parse::<IpAddr>() {
            Ok(address) => Subject::Address(address),
            Err(_) => Subject::Name(host),
        };
        let key = key_for(self.seed.wrapping_add(100));
        let leaf = issue(
            subject,
            certificate,
            signing_key(&key).as_ref(),
            self.key().as_ref(),
        );
        let config = ServerConfig::builder_with_provider(crypto())
            .with_safe_default_protocol_versions()
            .expect("ring supports the default TLS versions")
            .with_no_client_auth()
            .with_single_cert(vec![leaf], PrivateKeyDer::Pkcs8(key))
            .expect("the test certificate matches its key");
        TestTlsServer {
            acceptor: TlsAcceptor::from(Arc::new(config)),
        }
    }

    fn root(&self) -> CertificateDer<'static> {
        let key = self.key();
        issue(
            Subject::Authority,
            TestCertificate::Valid,
            key.as_ref(),
            key.as_ref(),
        )
    }

    fn key(&self) -> Arc<dyn SigningKey> {
        signing_key(&key_for(self.seed))
    }
}

impl TestTlsServer {
    pub async fn accept(&self, stream: TcpStream) -> io::Result<TlsStream<TcpStream>> {
        self.acceptor.accept(stream).await
    }
}

/// An Ed25519 key whose secret is one byte repeated.
fn key_for(seed: u8) -> PrivatePkcs8KeyDer<'static> {
    let mut der = vec![
        0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04,
        0x20,
    ];
    der.extend([seed; 32]);
    PrivatePkcs8KeyDer::from(der)
}

fn signing_key(key: &PrivatePkcs8KeyDer<'_>) -> Arc<dyn SigningKey> {
    ring::sign::any_eddsa_type(key).expect("the test key is an Ed25519 key")
}
