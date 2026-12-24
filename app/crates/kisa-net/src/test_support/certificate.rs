//! Writes X.509 certificates, only as much of the format as a TLS client checks.

use std::net::IpAddr;

use rustls::SignatureScheme;
use rustls::pki_types::CertificateDer;
use rustls::sign::SigningKey;

use super::TestCertificate;

const INTEGER: u8 = 0x02;
const BIT_STRING: u8 = 0x03;
const OCTET_STRING: u8 = 0x04;
const OBJECT_ID: u8 = 0x06;
const UTF8_STRING: u8 = 0x0c;
const UTC_TIME: u8 = 0x17;
const SEQUENCE: u8 = 0x30;
const SET: u8 = 0x31;
const VERSION: u8 = 0xa0;
const EXTENSIONS: u8 = 0xa3;
const DNS_NAME: u8 = 0x82;
const IP_ADDRESS: u8 = 0x87;

const ED25519: &[u8] = &[0x2b, 0x65, 0x70];
const ECDSA_WITH_SHA256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02];
const COMMON_NAME: &[u8] = &[0x55, 0x04, 0x03];
const SUBJECT_ALT_NAME: &[u8] = &[0x55, 0x1d, 0x11];
const BASIC_CONSTRAINTS: &[u8] = &[0x55, 0x1d, 0x13];

pub(super) enum Subject<'a> {
    Authority,
    Name(&'a str),
    Address(IpAddr),
}

pub(super) fn issue(
    subject: Subject<'_>,
    validity: TestCertificate,
    key: &dyn SigningKey,
    issuer: &dyn SigningKey,
) -> CertificateDer<'static> {
    let (common_name, extension) = match subject {
        Subject::Authority => (
            "Kisa test authority",
            extension(BASIC_CONSTRAINTS, &tlv(SEQUENCE, &[0x01, 0x01, 0xff])),
        ),
        Subject::Name(name) => (
            "Kisa test server",
            extension(
                SUBJECT_ALT_NAME,
                &tlv(SEQUENCE, &tlv(DNS_NAME, name.as_bytes())),
            ),
        ),
        Subject::Address(address) => {
            let octets = match address {
                IpAddr::V4(v4) => v4.octets().to_vec(),
                IpAddr::V6(v6) => v6.octets().to_vec(),
            };
            (
                "Kisa test server",
                extension(SUBJECT_ALT_NAME, &tlv(SEQUENCE, &tlv(IP_ADDRESS, &octets))),
            )
        }
    };
    let (from, to) = match validity {
        TestCertificate::Valid => ("200101000000Z", "491231235959Z"),
        TestCertificate::Expired => ("200101000000Z", "200102000000Z"),
        TestCertificate::NotYetValid => ("491230000000Z", "491231235959Z"),
    };
    let public_key = key.public_key().expect("test keys know their public key");
    let signer = issuer
        .choose_scheme(&[
            SignatureScheme::ED25519,
            SignatureScheme::ECDSA_NISTP256_SHA256,
        ])
        .expect("the issuer has a key of either kind");
    let algorithm = match signer.scheme() {
        SignatureScheme::ED25519 => ED25519,
        _ => ECDSA_WITH_SHA256,
    };
    let algorithm = tlv(SEQUENCE, &tlv(OBJECT_ID, algorithm));

    let body = tlv(
        SEQUENCE,
        &[
            tlv(VERSION, &tlv(INTEGER, &[2])),
            tlv(INTEGER, &[1]),
            algorithm.clone(),
            name("Kisa test authority"),
            tlv(
                SEQUENCE,
                &[tlv(UTC_TIME, from.as_bytes()), tlv(UTC_TIME, to.as_bytes())].concat(),
            ),
            name(common_name),
            public_key.as_ref().to_vec(),
            tlv(EXTENSIONS, &tlv(SEQUENCE, &extension)),
        ]
        .concat(),
    );
    let signature = signer.sign(&body).expect("signing with a test key works");
    // The leading zero says that no bits of the last byte are unused.
    let signature = [&[0], signature.as_slice()].concat();

    CertificateDer::from(tlv(
        SEQUENCE,
        &[body, algorithm, tlv(BIT_STRING, &signature)].concat(),
    ))
}

fn name(common_name: &str) -> Vec<u8> {
    let attribute = [
        tlv(OBJECT_ID, COMMON_NAME),
        tlv(UTF8_STRING, common_name.as_bytes()),
    ]
    .concat();
    tlv(SEQUENCE, &tlv(SET, &tlv(SEQUENCE, &attribute)))
}

fn extension(id: &[u8], value: &[u8]) -> Vec<u8> {
    let parts = [tlv(OBJECT_ID, id), tlv(OCTET_STRING, value)].concat();
    tlv(SEQUENCE, &parts)
}

fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    // DER allows only the shortest form of a length.
    match content.len() {
        length @ 0..0x80 => out.push(length as u8),
        length @ 0x80..0x100 => out.extend([0x81, length as u8]),
        length => {
            out.push(0x82);
            out.extend((length as u16).to_be_bytes());
        }
    }
    out.extend(content);
    out
}
