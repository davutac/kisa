#![allow(clippy::unwrap_used)]

use std::net::{Ipv4Addr, Ipv6Addr};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::*;
use crate::error::CertificateProblem;
use crate::test_support::{TestAuthority, TestCertificate, TestTlsServer};

const WITHIN: Duration = Duration::from_secs(30);

async fn listen() -> (TcpListener, MailServer) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let server = MailServer {
        host: "127.0.0.1".into(),
        port: listener.local_addr().unwrap().port(),
        security: ServerSecurity::Tls,
    };
    (listener, server)
}

/// Connects to a TLS server whose certificate is for `host`.
async fn connect_to(host: &str, certificate: TestCertificate) -> Result<MailStream, ConnectError> {
    let authority = TestAuthority::new(1);
    let (listener, server) = listen().await;
    let tls = authority.server(host, certificate);
    let serving = tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        // Fails when the client refuses the certificate.
        let _ = tls.accept(tcp).await;
    });
    let connected = MailStream::connect(&authority.client(), &server, WITHIN).await;
    serving.await.unwrap();
    connected
}

#[tokio::test]
async fn encrypts_from_the_first_byte() {
    let stream = connect_to("127.0.0.1", TestCertificate::Valid)
        .await
        .unwrap();
    assert!(stream.is_encrypted());
}

#[tokio::test]
async fn refuses_each_bad_certificate_for_its_own_reason() {
    for (host, certificate, problem) in [
        (
            "mail.example.com",
            TestCertificate::Valid,
            CertificateProblem::WrongName,
        ),
        (
            "127.0.0.1",
            TestCertificate::Expired,
            CertificateProblem::Expired,
        ),
        (
            "127.0.0.1",
            TestCertificate::NotYetValid,
            CertificateProblem::NotYetValid,
        ),
    ] {
        assert_eq!(
            connect_to(host, certificate).await.err(),
            Some(ConnectError::Certificate(problem))
        );
    }
}

#[tokio::test]
async fn refuses_an_issuer_it_does_not_trust() {
    let (listener, server) = listen().await;
    let tls = TestAuthority::new(2).server("127.0.0.1", TestCertificate::Valid);
    tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let _ = tls.accept(tcp).await;
    });
    let refused = MailStream::connect(&TestAuthority::new(1).client(), &server, WITHIN).await;
    assert!(matches!(refused.err(), Some(ConnectError::Certificate(_))));
}

/// The operating system's own check, which every real connection uses, must not accept a
/// certificate nobody installed.
#[tokio::test]
async fn the_systems_check_refuses_a_made_up_certificate() {
    let (listener, server) = listen().await;
    let tls = TestTlsServer::made_up(Ipv4Addr::LOCALHOST.into());
    tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let _ = tls.accept(tcp).await;
    });
    let refused = MailStream::connect(&Tls::system().unwrap(), &server, WITHIN).await;
    assert!(
        matches!(refused, Err(ConnectError::Certificate(_))),
        "{refused:?}"
    );
}

#[tokio::test]
async fn starttls_stays_plain_until_asked_and_encrypts_after() {
    let authority = TestAuthority::new(1);
    let (listener, mut server) = listen().await;
    server.security = ServerSecurity::StartTls;
    let tls = authority.server("127.0.0.1", TestCertificate::Valid);
    let serving = tokio::spawn(async move {
        let (mut tcp, _) = listener.accept().await.unwrap();
        let mut asked = [0; 4];
        tcp.read_exact(&mut asked).await.unwrap();
        let mut encrypted = tls.accept(tcp).await.unwrap();
        let mut secret = [0; 6];
        encrypted.read_exact(&mut secret).await.unwrap();
        (asked, secret)
    });

    let mut stream = MailStream::connect(&authority.client(), &server, WITHIN)
        .await
        .unwrap();
    assert!(!stream.is_encrypted());
    stream.write_all(b"TLS?").await.unwrap();
    let mut stream = stream.start_tls(WITHIN).await.unwrap();
    assert!(stream.is_encrypted());
    stream.write_all(b"secret").await.unwrap();
    stream.flush().await.unwrap();

    assert_eq!(serving.await.unwrap(), (*b"TLS?", *b"secret"));
}

#[tokio::test]
async fn tells_a_server_that_does_not_speak_tls_from_one_that_hangs_up() {
    let authority = TestAuthority::new(1);
    let (listener, server) = listen().await;
    tokio::spawn(async move {
        let (mut plain, _) = listener.accept().await.unwrap();
        plain.write_all(b"220 plain text here\r\n").await.unwrap();
        let mut hello = Vec::new();
        let _ = plain.read_to_end(&mut hello).await;
        let (mut leaving, _) = listener.accept().await.unwrap();
        let mut first = [0; 1];
        leaving.read_exact(&mut first).await.unwrap();
    });
    let client = authority.client();
    let plain = MailStream::connect(&client, &server, WITHIN).await;
    assert_eq!(plain.err(), Some(ConnectError::Tls));
    let gone = MailStream::connect(&client, &server, WITHIN).await;
    assert_eq!(gone.err(), Some(ConnectError::Closed));
}

#[tokio::test(start_paused = true)]
async fn gives_up_on_a_silent_handshake() {
    let (_listener, server) = listen().await;
    let silent = MailStream::connect(&TestAuthority::new(1).client(), &server, WITHIN).await;
    assert_eq!(silent.err(), Some(ConnectError::TimedOut));
}

#[tokio::test]
async fn tells_an_unknown_name_from_an_unreachable_server() {
    let client = TestAuthority::new(1).client();
    let (listener, mut server) = listen().await;
    drop(listener);
    let refused = MailStream::connect(&client, &server, WITHIN).await;
    assert_eq!(refused.err(), Some(ConnectError::Unreachable));

    // Longer than a DNS label can be, so the system refuses it without asking anyone.
    server.host = format!("{}.invalid", "a".repeat(64));
    let unnamed = MailStream::connect(&client, &server, WITHIN).await;
    assert_eq!(unnamed.err(), Some(ConnectError::InvalidName));
    assert_eq!(connect_any(Vec::new()).await.err(), Some(ConnectError::Dns));
}

#[tokio::test]
async fn moves_on_to_the_next_address_when_one_refuses() {
    let (gone, dead) = listen().await;
    drop(gone);
    let (_listener, live) = listen().await;
    let address = |port| SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let stream = connect_any(vec![address(dead.port), address(live.port)])
        .await
        .unwrap();
    assert_eq!(stream.peer_addr().unwrap().port(), live.port);
}

#[test]
fn alternates_address_families_keeping_the_first() {
    let v4 = |last| SocketAddr::from((Ipv4Addr::new(192, 0, 2, last), 1));
    let v6 = |last| SocketAddr::from((Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, last), 1));
    assert_eq!(
        alternate_families(vec![v6(1), v6(2), v4(1), v4(2), v4(3)]),
        vec![v6(1), v4(1), v6(2), v4(2), v4(3)]
    );
}
