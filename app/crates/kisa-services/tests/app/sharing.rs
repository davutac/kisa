//! Opening the Electron app's own mailbox. The folder is a temporary one.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use kisa_contracts::{AppSettings, Sealer, StartupReply, ThreadSummary};
use kisa_db::{
    DatabaseKey, MIGRATIONS, PageCache, apply_migrations_from, database_key_path, database_path,
    open_encrypted, seal_database_key,
};
use kisa_electron::{SharedMailbox, SharedMailboxError};
use kisa_secrets::{ElectronSealer, KeyFileSealer, SealingKeyError, SignIn, Vault, database_key};
use tempfile::TempDir;

use crate::support::{App, GMAIL, Profile, STUDIO, account_id};

/// The last release of the Electron app has these, and not the two after them.
const RELEASED_MIGRATIONS: usize = 10;

/// Stands in for the Keychain.
struct Password(Option<&'static [u8]>);

impl Password {
    const MADE_UP: Self = Self(Some(b"made up"));

    fn sealer(&self) -> ElectronSealer {
        ElectronSealer::of_macos(self.0.expect("a password"))
    }
}

impl Vault for Password {
    fn unlock(&self, _: &Path) -> Result<Arc<dyn Sealer>, SealingKeyError> {
        match self.0 {
            Some(_) => Ok(Arc::new(self.sealer())),
            None => Err(SealingKeyError::Refused),
        }
    }
}

/// What the released app leaves: a mailbox, its key, and settings.
fn left_by_the_electron_app() -> TempDir {
    let directory = tempfile::tempdir().expect("a folder");
    let database = database_path(&directory.path().join("kisa"), false);
    fs::create_dir_all(database.parent().expect("a folder")).expect("it is made");
    let key = DatabaseKey::generate().expect("a key");
    let mut connection = open_encrypted(&database, &key, PageCache::Writer).expect("it opens");
    apply_migrations_from(&mut connection, &MIGRATIONS[..RELEASED_MIGRATIONS]).expect("a schema");
    seal_database_key(
        &database_key_path(&database),
        &key,
        &KeyFileSealer(&Password::MADE_UP.sealer()),
    )
    .expect("a key file");

    directory
}

fn any(_: &ThreadSummary) -> bool {
    true
}

#[tokio::test(flavor = "multi_thread")]
async fn the_electron_apps_mailbox_is_used_in_place_and_stays_readable_to_it() {
    let directory = left_by_the_electron_app();
    let database = database_path(&directory.path().join("kisa"), false);
    let key_file = fs::read(database_key_path(&database)).expect("a key file");
    let before = fs::read(&database).expect("a database");
    let profile = Arc::new(Profile::sharing(directory, Arc::new(Password::MADE_UP)));

    let app = App::open(Arc::clone(&profile));
    // Written by the other app after this one was launched, and before it had the lock.
    let settings = AppSettings {
        animations_enabled: !AppSettings::default().animations_enabled,
        ..AppSettings::default()
    };
    fs::write(
        profile.shared().folder().join("app-settings.json"),
        serde_json::to_string(&settings).expect("settings"),
    )
    .expect("they are written");
    let StartupReply::Ready { app_settings, .. } = app.start_app().await else {
        panic!("the app starts")
    };
    assert_eq!(app_settings, settings);
    app.thread(STUDIO, "Contract for the spring campaign", any)
        .await;

    // While it runs nobody else gets in.
    let own = profile.directory.path().join("other");
    let other = SharedMailbox::find(profile.directory.path(), &own, || {}).expect("a mailbox");
    assert!(matches!(other.open(), Err(SharedMailboxError::InUse)));
    app.kisa.shut_down().await;
    profile.shared().close();
    other.open().expect("the mailbox is free");

    // The other app's key file is untouched, and it can read the accounts added here.
    assert_eq!(
        fs::read(database_key_path(&database)).expect("a key file"),
        key_file
    );
    let sealer = Password::MADE_UP.sealer();
    let key = database_key(&sealer, &database).expect("a key");
    let connection = open_encrypted(&database, &key, PageCache::Writer).expect("it opens");
    for account in [STUDIO, GMAIL] {
        let sealed: Vec<u8> = connection
            .query_row(
                "SELECT credentials FROM mail_accounts WHERE account_id = ?1",
                [account],
                |row| row.get(0),
            )
            .expect("an account");
        SignIn::open(&sealer, &account_id(account), &sealed).expect("its sign-in");
    }

    // What there was before is still there.
    let backup = profile.directory.path().join("own/kisa-before-sharing");
    assert_eq!(
        fs::read(backup.join("mail.sqlite")).expect("a copy"),
        before
    );
    assert_eq!(
        fs::read(backup.join("mail.sqlite.key")).expect("a copy"),
        key_file
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mailbox_that_is_open_elsewhere_or_refused_is_not_touched_and_can_be_tried_again() {
    let directory = left_by_the_electron_app();
    let database = database_path(&directory.path().join("kisa"), false);
    let before = fs::read(&database).expect("a database");
    let own = directory.path().join("other");
    let other = SharedMailbox::find(directory.path(), &own, || {}).expect("a mailbox");
    other.open().expect("the mailbox is free");
    let app = App::open(Arc::new(Profile::sharing(
        directory,
        Arc::new(Password(None)),
    )));

    let StartupReply::Failed { message, .. } = app.start_app().await else {
        panic!("it is in use")
    };
    assert_eq!(message, SharedMailboxError::InUse.to_string());
    other.close();
    let StartupReply::Failed { message, .. } = app.start_app().await else {
        panic!("the key was refused")
    };
    assert_eq!(message, SealingKeyError::Refused.to_string());

    assert_eq!(fs::read(&database).expect("a database"), before);
}
