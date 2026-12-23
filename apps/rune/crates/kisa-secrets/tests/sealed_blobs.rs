//! What is sealed for one account opens for that account alone, and nothing of it is ever printed.

use kisa_contracts::{AccountId, SealContext, SealError, Sealer};
use kisa_db::KeySealer;
use kisa_secrets::{
    KeyFileSealer, KeyStore, MemoryKeyStore, SecretSealer, SignIn, linux_credential_storage_message,
};
use secrecy::{ExposeSecret, SecretString};

const PRIVATE: &str = "abcd-\"efgh\"-\\ijkl-mnöp";

fn sealer(key: u8) -> SecretSealer {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let store = MemoryKeyStore::default();
    store.write(&[key; 32]).expect("a key");

    SecretSealer::unlock(&store, &directory.path().join("mail.sqlite")).expect("a sealer")
}

fn account(address: &str) -> AccountId {
    AccountId::try_from(address).expect("a valid address")
}

fn contains(bytes: &[u8], text: &str) -> bool {
    bytes
        .windows(text.len())
        .any(|window| window == text.as_bytes())
}

#[test]
fn a_blob_opens_only_for_what_it_was_sealed_for() {
    let sealer = sealer(1);
    let (ana, ben) = (account("ana@kisa.example"), account("ben@kisa.example"));
    let contexts = [
        SealContext::DatabaseKey,
        SealContext::Account(&ana),
        SealContext::Account(&ben),
    ];

    for sealed_for in contexts {
        let sealed = Sealer::seal(&sealer, sealed_for, PRIVATE.as_bytes()).expect("a blob");
        assert!(!contains(&sealed, "abcd"));

        for opened_for in contexts {
            let opened = Sealer::open(&sealer, opened_for, &sealed);

            if opened_for == sealed_for {
                assert_eq!(*opened.expect("its own"), PRIVATE.as_bytes());
            } else {
                assert_eq!(opened, Err(SealError::Unreadable));
            }
        }
    }
}

#[test]
fn the_database_key_and_an_account_never_open_each_other() {
    let sealer = sealer(1);
    let ana = account("ana@kisa.example");
    let key = KeySealer::seal(&KeyFileSealer(&sealer), b"key").expect("a blob");
    let credentials = Sealer::seal(&sealer, SealContext::Account(&ana), b"key").expect("a blob");

    assert_eq!(
        *KeySealer::open(&KeyFileSealer(&sealer), &key).expect("the key"),
        b"key"
    );
    assert!(KeySealer::open(&KeyFileSealer(&sealer), &credentials).is_err());
    assert!(Sealer::open(&sealer, SealContext::Account(&ana), &key).is_err());
}

#[test]
fn a_changed_blob_or_another_key_opens_nothing() {
    let ana = account("ana@kisa.example");
    let context = SealContext::Account(&ana);
    let sealed = Sealer::seal(&sealer(1), context, PRIVATE.as_bytes()).expect("a blob");
    let open = |sealed: &[u8]| Sealer::open(&sealer(1), context, sealed);

    assert_eq!(
        Sealer::open(&sealer(2), context, &sealed),
        Err(SealError::Unreadable)
    );

    for index in 0..sealed.len() {
        let mut changed = sealed.clone();
        changed[index] ^= 1;
        assert_eq!(open(&changed), Err(SealError::Unreadable), "byte {index}");
        assert_eq!(
            open(&sealed[..index]),
            Err(SealError::Unreadable),
            "{index} bytes"
        );
    }
}

/// The same password in two rows must not show as the same bytes.
#[test]
fn sealing_twice_gives_different_blobs() {
    let sealer = sealer(1);
    let seal = || Sealer::seal(&sealer, SealContext::DatabaseKey, b"same").expect("a blob");

    assert_ne!(seal(), seal());
}

/// Blobs outlive the version that wrote them. This one was sealed by the first.
#[test]
fn a_blob_from_the_first_version_still_opens() {
    let sealed = include_bytes!("fixtures/account-v1.bin");
    let opened = SignIn::open(&sealer(1), &account("ana@kisa.example"), sealed);

    assert!(
        matches!(opened, Ok(SignIn::Password(password)) if password.expose_secret() == PRIVATE)
    );
}

#[test]
fn sign_ins_come_back_as_the_kind_they_were() {
    let sealer = sealer(1);
    let ana = account("ana@kisa.example");
    let password = SignIn::Password(SecretString::from(PRIVATE));
    let microsoft = SignIn::MicrosoftOauth {
        refresh_token: SecretString::from(PRIVATE),
    };
    let json = |sign_in: &SignIn| {
        let sealed = sign_in.seal(&sealer, &ana).expect("a blob");
        let text = Sealer::open(&sealer, SealContext::Account(&ana), &sealed).expect("the text");

        (sealed, String::from_utf8(text.to_vec()).expect("JSON"))
    };

    let (sealed, text) = json(&password);
    assert_eq!(
        text,
        r#"{"kind":"password","password":"abcd-\"efgh\"-\\ijkl-mnöp"}"#
    );
    let opened = SignIn::open(&sealer, &ana, &sealed);
    assert!(matches!(opened, Ok(SignIn::Password(found)) if found.expose_secret() == PRIVATE));
    assert!(matches!(
        SignIn::open(&sealer, &account("ben@kisa.example"), &sealed),
        Err(SealError::Unreadable)
    ));

    let (sealed, text) = json(&microsoft);
    assert_eq!(
        text,
        r#"{"kind":"microsoft-oauth","refreshToken":"abcd-\"efgh\"-\\ijkl-mnöp"}"#
    );
    let opened = SignIn::open(&sealer, &ana, &sealed);
    assert!(
        matches!(opened, Ok(SignIn::MicrosoftOauth { refresh_token }) if refresh_token.expose_secret() == PRIVATE)
    );
}

/// A sealed text that is not a sign-in must never be sent to a server as one.
#[test]
fn anything_but_a_sign_in_is_refused() {
    let sealer = sealer(1);
    let ana = account("ana@kisa.example");

    for text in [
        "",
        "abcd",
        "{}",
        r#"{"accessToken":"abcd"}"#,
        r#"{"password":"abcd"}"#,
        r#"{"kind":"password"}"#,
        r#"{"kind":"password","password":""}"#,
        r#"{"kind":"password","refreshToken":"abcd"}"#,
        r#"{"kind":"microsoft-oauth","password":"abcd"}"#,
        r#"{"kind":"other","password":"abcd"}"#,
    ] {
        let sealed =
            Sealer::seal(&sealer, SealContext::Account(&ana), text.as_bytes()).expect("a blob");
        let error = SignIn::open(&sealer, &ana, &sealed).expect_err("not a sign-in");

        assert_eq!(error, SealError::Unreadable, "{text}");
    }
}

#[test]
fn secrets_are_never_printed() {
    let store = MemoryKeyStore::default();
    store.write(&[0xAB; 32]).expect("a key");
    let printed = format!(
        "{:?} {store:?} {:?} {:?}",
        sealer(0xAB),
        SignIn::Password(SecretString::from(PRIVATE)),
        SignIn::MicrosoftOauth {
            refresh_token: SecretString::from(PRIVATE)
        },
    );

    for secret in ["abcd", "171", "ab, ab", "AB"] {
        assert!(!printed.contains(secret), "{printed}");
    }
}

#[test]
fn a_linux_user_is_told_which_store_to_unlock() {
    for desktop in ["KDE", "KDE:Plasma", " plasmawayland "] {
        assert!(linux_credential_storage_message(Some(desktop)).contains("KWallet"));
    }

    for desktop in [None, Some("sway"), Some("GNOME-Classic:GNOME")] {
        assert!(linux_credential_storage_message(desktop).contains("GNOME Keyring"));
    }
}
