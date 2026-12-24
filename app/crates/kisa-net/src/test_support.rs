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
        TestTlsServer::new(leaf, key)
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
    /// Has a certificate that is right for `host` in all but who made it, with a key of the kind
    /// real servers have. Windows cannot read the Ed25519 keys of the others, and so would not get
    /// as far as judging it.
    #[cfg(test)]
    pub(crate) fn made_up(host: IpAddr) -> Self {
        let der = PrivatePkcs8KeyDer::from(P256_KEY);
        let key = ring::sign::any_ecdsa_type(&PrivateKeyDer::Pkcs8(der.clone_key()))
            .expect("the test key is a P-256 key");
        let leaf = issue(
            Subject::Address(host),
            TestCertificate::Valid,
            key.as_ref(),
            key.as_ref(),
        );
        Self::new(leaf, der)
    }

    fn new(leaf: CertificateDer<'static>, key: PrivatePkcs8KeyDer<'static>) -> Self {
        let config = ServerConfig::builder_with_provider(crypto())
            .with_safe_default_protocol_versions()
            .expect("ring supports the default TLS versions")
            .with_no_client_auth()
            .with_single_cert(vec![leaf], PrivateKeyDer::Pkcs8(key))
            .expect("the test certificate matches its key");
        Self {
            acceptor: TlsAcceptor::from(Arc::new(config)),
        }
    }

    pub async fn accept(&self, stream: TcpStream) -> io::Result<TlsStream<TcpStream>> {
        self.acceptor.accept(stream).await
    }
}

#[cfg(test)]
const P256_KEY: &[u8] = &[
    0x30, 0x81, 0x87, 0x02, 0x01, 0x00, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02,
    0x01, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x04, 0x6d, 0x30, 0x6b, 0x02,
    0x01, 0x01, 0x04, 0x20, 0xd3, 0x30, 0x1c, 0xed, 0xab, 0x77, 0x34, 0xf0, 0x9d, 0xc1, 0x83, 0x1f,
    0x30, 0x42, 0xab, 0xbf, 0x0c, 0x1c, 0x37, 0x51, 0x2f, 0x30, 0x39, 0x08, 0x28, 0x47, 0xf5, 0xaa,
    0xb5, 0x27, 0x35, 0xab, 0xa1, 0x44, 0x03, 0x42, 0x00, 0x04, 0x7e, 0x00, 0x54, 0x61, 0x70, 0x38,
    0x5e, 0xe2, 0x76, 0x43, 0xa6, 0xbe, 0x08, 0x06, 0x97, 0x3e, 0xbe, 0xc4, 0x06, 0xb9, 0x62, 0x47,
    0x13, 0x6d, 0x61, 0x25, 0x69, 0x17, 0x15, 0xf1, 0x59, 0x2b, 0x64, 0x8d, 0x63, 0x9d, 0x73, 0x26,
    0xa3, 0xcc, 0xca, 0x74, 0xed, 0x4c, 0x24, 0x8b, 0xf0, 0xf6, 0x83, 0x86, 0xd6, 0x9f, 0xe1, 0xb2,
    0x70, 0x11, 0x1b, 0x24, 0xe5, 0xc9, 0xef, 0xce, 0xd8, 0xee,
];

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
