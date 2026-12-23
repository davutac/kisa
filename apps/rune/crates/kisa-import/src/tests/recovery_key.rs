use std::fs;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use kisa_contracts::SaveOutcome;
use kisa_db::DatabaseKey;

use super::support::FakeShell;
use crate::export_recovery_key;
use crate::recovery_key::{InvalidRecoveryKey, decode, encode};

fn key() -> DatabaseKey {
    DatabaseKey::from_bytes(&[7; 32]).unwrap()
}

#[tokio::test]
async fn stops_before_choosing_a_destination_when_the_warning_is_cancelled() {
    let shell = FakeShell::answering(false);

    let outcome = export_recovery_key(&*shell, key(), false).await;

    assert_eq!(outcome, Ok(SaveOutcome::Cancelled));
    assert!(shell.save_dialogs.lock().unwrap().is_empty());
    let question = &shell.questions.lock().unwrap()[0];
    assert!(question.warning && !question.accept_is_default);
}

#[tokio::test]
async fn writes_a_versioned_portable_key_file() {
    let folder = tempfile::tempdir().unwrap();
    let destination = folder.path().join("recovery.kisa-key");
    let shell = FakeShell::answering(true);
    *shell.save_path.lock().unwrap() = Some(destination.clone());

    let outcome = export_recovery_key(&*shell, key(), true).await;

    assert_eq!(outcome, Ok(SaveOutcome::Saved));
    // The very bytes the TypeScript app writes.
    assert_eq!(
        fs::read_to_string(&destination).unwrap(),
        format!(
            "{{\n  \"format\": \"kisa-database-recovery-key\",\n  \"key\": \"{}\",\n  \"version\": 1\n}}\n",
            STANDARD.encode([7; 32])
        )
    );
    assert_eq!(
        shell.save_dialogs.lock().unwrap()[0].default_name,
        "Kisa Development Database Recovery Key.kisa-key"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn writes_the_recovery_key_with_owner_only_permissions() {
    use std::os::unix::fs::PermissionsExt;

    let folder = tempfile::tempdir().unwrap();
    let destination = folder.path().join("recovery.kisa-key");
    // An older file that others could read, which the user chose to replace.
    fs::write(&destination, "something longer than nothing").unwrap();
    fs::set_permissions(&destination, PermissionsExt::from_mode(0o644)).unwrap();
    let shell = FakeShell::answering(true);
    *shell.save_path.lock().unwrap() = Some(destination.clone());

    let outcome = export_recovery_key(&*shell, key(), false).await;

    assert_eq!(outcome, Ok(SaveOutcome::Saved));
    let mode = fs::metadata(&destination).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn rejects_keys_that_do_not_match_the_database_key_size() {
    let file = format!(
        r#"{{"format":"kisa-database-recovery-key","key":"{}","version":1}}"#,
        STANDARD.encode([7; 31])
    );

    assert_eq!(decode(file.as_bytes()).err(), Some(InvalidRecoveryKey));
    assert_eq!(
        InvalidRecoveryKey.to_string(),
        "Database recovery key is invalid"
    );
}

#[test]
fn decodes_a_valid_exported_key_and_rejects_another_file_format() {
    let encoded = encode(&key()).unwrap();
    assert_eq!(decode(&encoded).unwrap().as_bytes(), key().as_bytes());

    let text = String::from_utf8(encoded.to_vec()).unwrap();
    for other in [
        r#"{"format":"something-else"}"#.to_owned(),
        text.replace("recovery-key", "import"),
        text.replace("\"version\": 1", "\"version\": 2"),
    ] {
        assert_eq!(decode(other.as_bytes()).err(), Some(InvalidRecoveryKey));
    }
}
