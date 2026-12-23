//! Secrets sealed by Electron 45.7.0's `safeStorage` on macOS, with `--use-mock-keychain`, whose
//! password is always the same. Nothing in them is real.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use kisa_contracts::{AccountId, SealContext, SealError, Sealer};
use kisa_db::database_key_path;
use kisa_secrets::{ElectronSealer, SignIn, database_key};
use secrecy::ExposeSecret;

const PASSWORD: &[u8] = b"mock_password";

/// The last fills whole blocks, which adds one of padding alone.
const SEALED: [(&str, &str); 3] = [
    (
        r#"{"kind":"password","password":"made up 🔑"}"#,
        "djEw0KonNF08M8Hp7borffbE2tR+xUgTjbMOOuMtw5hBsB8+Feb0EybfdFX57kVJcz7l",
    ),
    (
        "AQYLEBUaHyQpLjM4PUJHTFFWW2BlanR5fgOIjZKXnKE=",
        "djEwmMbuaya8bqS2TzrnocDIfU3CkZOoeTpSap+R0wo9wBb9bdt0ZzoQIDdQPqYYMiPM",
    ),
    (
        "sixteen bytes!!!",
        "djEw0JVg+eHKYodEXAGPqKMCnigOTj1yYpdVeeUaGWQVyas=",
    ),
];

fn bytes(text: &str) -> Vec<u8> {
    STANDARD.decode(text).expect("base64")
}

#[test]
fn seals_and_opens_as_electron_does() {
    let sealer = ElectronSealer::of_macos(PASSWORD);

    for (text, sealed) in SEALED {
        let context = SealContext::DatabaseKey;
        let opened = sealer.open(context, &bytes(sealed)).expect("it opens");
        assert_eq!(*opened, text.as_bytes());
        let ours = sealer.seal(context, text.as_bytes()).expect("it seals");
        assert_eq!(ours, bytes(sealed));
    }
}

#[test]
fn opens_the_electron_apps_sign_ins_and_database_key() {
    let sealer = ElectronSealer::of_macos(PASSWORD);
    let account = AccountId::new("me@example.com").expect("an address");
    let directory = tempfile::tempdir().expect("a folder");
    let database = directory.path().join("mail.sqlite");
    let key_file = database_key_path(&database);
    std::fs::write(&key_file, bytes(SEALED[1].1)).expect("a key file");

    let sign_in = SignIn::open(&sealer, &account, &bytes(SEALED[0].1)).expect("a sign-in");
    let key = database_key(&sealer, &database).expect("a key");

    let SignIn::Password(password) = sign_in else {
        panic!("another kind")
    };
    assert_eq!(password.expose_secret(), "made up 🔑");
    assert_eq!(key.to_base64().as_str(), SEALED[1].0);
}

#[test]
fn a_secret_that_does_not_open_is_unreadable_and_a_key_file_is_left_alone() {
    let sealed = bytes(SEALED[1].1);
    let directory = tempfile::tempdir().expect("a folder");
    let database = directory.path().join("mail.sqlite");
    std::fs::write(database_key_path(&database), &sealed).expect("a key file");
    let other = ElectronSealer::of_macos(b"another password");

    let ours = ElectronSealer::of_macos(PASSWORD);
    for broken in [&b""[..], b"v10", b"KISA1", &sealed[..sealed.len() - 1]] {
        let opened = ours.open(SealContext::DatabaseKey, broken);
        assert_eq!(opened.err(), Some(SealError::Unreadable));
    }
    assert!(database_key(&other, &database).is_err());

    let left = std::fs::read(database_key_path(&database)).expect("the key file");
    assert_eq!(left, sealed);
}
