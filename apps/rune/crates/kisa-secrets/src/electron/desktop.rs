//! The two stores that Linux desktops come with, reached over D-Bus.
//!
//! Electron picks one by the desktop it runs under. The user may have changed desktops since, so
//! both are looked into, that desktop's own first: looking may ask the user to unlock it.

use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use rune_dbus::{Connection, MatchRule, ObjectPath, Value};
use zeroize::Zeroizing;

use super::{APP_NAMES, ElectronSealer};
use crate::sealer::SealingKeyError;
use crate::unavailable::is_kde;

const REPLY: Duration = Duration::from_secs(25);
/// For a question the user answers.
const ANSWER: Duration = Duration::from_secs(300);

type Password = Zeroizing<Vec<u8>>;

#[derive(Clone, Copy)]
enum Store {
    SecretService,
    /// Its name on the bus, and the object there.
    KWallet(&'static str, &'static str),
}

const SECRET_SERVICE: [Store; 1] = [Store::SecretService];
const KWALLETS: [Store; 3] = [
    Store::KWallet("org.kde.kwalletd6", "/modules/kwalletd6"),
    Store::KWallet("org.kde.kwalletd5", "/modules/kwalletd5"),
    Store::KWallet("org.kde.kwalletd", "/modules/kwalletd"),
];

pub(super) fn sealers(
    _: &Path,
) -> impl Iterator<Item = Result<Option<ElectronSealer>, SealingKeyError>> {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").ok();
    let [first, second]: [&[Store]; 2] = if is_kde(desktop.as_deref()) {
        [&KWALLETS, &SECRET_SERVICE]
    } else {
        [&SECRET_SERVICE, &KWALLETS]
    };
    let connection = Connection::session().ok();
    let none = connection
        .is_none()
        .then_some(Err(SealingKeyError::Unavailable));

    let found = connection.into_iter().flat_map(move |connection| {
        first
            .iter()
            .chain(second)
            .flat_map(|store| APP_NAMES.map(|name| (*store, name)))
            .map(move |(store, name)| {
                let password = match store {
                    Store::SecretService => from_secret_service(&connection, name),
                    Store::KWallet(service, path) => from_kwallet(&connection, service, path, name),
                };

                match password {
                    Ok(password) => {
                        Ok(password.map(|password| ElectronSealer::of_linux(&password)))
                    }
                    // Not every desktop has both.
                    Err(error) if error.is_service_unavailable() => Ok(None),
                    Err(_) => Err(SealingKeyError::Unavailable),
                }
            })
    });

    none.into_iter().chain(found)
}

/// What the item with the app's name holds.
fn from_secret_service(connection: &Connection, name: &str) -> rune_dbus::Result<Option<Password>> {
    const NAME: &str = "org.freedesktop.secrets";
    const PATH: &str = "/org/freedesktop/secrets";
    const SERVICE: &str = "org.freedesktop.Secret.Service";
    const ITEM: &str = "org.freedesktop.Secret.Item";
    const SESSION: &str = "org.freedesktop.Secret.Session";

    let attributes = HashMap::from([("application", name)]);
    let (unlocked, locked): (Vec<ObjectPath>, Vec<ObjectPath>) = connection.call(
        Some(NAME),
        PATH,
        Some(SERVICE),
        "SearchItems",
        &(attributes,),
        REPLY,
    )?;
    let item = match (unlocked.into_iter().next(), locked.into_iter().next()) {
        (Some(item), _) => item,
        (None, Some(item)) => {
            let (_, prompt): (Vec<ObjectPath>, ObjectPath) = connection.call(
                Some(NAME),
                PATH,
                Some(SERVICE),
                "Unlock",
                &(vec![item.clone()],),
                REPLY,
            )?;
            // A refusal shows in the next step, which then fails.
            prompt_user(connection, NAME, prompt.as_str())?;
            item
        }
        (None, None) => return Ok(None),
    };

    // The secret crosses the user's own bus as it is, as it does for the Electron app.
    let (_, session): (Value, ObjectPath) = connection.call(
        Some(NAME),
        PATH,
        Some(SERVICE),
        "OpenSession",
        &("plain", Value::Str(String::new())),
        REPLY,
    )?;
    /// The session, parameters for a cipher that is not used, the secret and its type.
    type Secret = (ObjectPath, Vec<u8>, Vec<u8>, String);
    let secret: rune_dbus::Result<(Secret,)> = connection.call_with_options(
        Some(NAME),
        item.as_str(),
        Some(ITEM),
        "GetSecret",
        &(&session,),
        REPLY,
        None,
        true,
    );
    let _ = connection.call::<_, ()>(
        Some(NAME),
        session.as_str(),
        Some(SESSION),
        "Close",
        &(),
        REPLY,
    );
    let ((_, _, password, _),) = secret?;

    Ok(Some(Zeroizing::new(password)).filter(|password| !password.is_empty()))
}

fn prompt_user(connection: &Connection, name: &str, prompt: &str) -> rune_dbus::Result<()> {
    const PROMPT: &str = "org.freedesktop.Secret.Prompt";

    // There is nothing to ask.
    if prompt == "/" {
        return Ok(());
    }

    let answered = connection.subscribe(
        MatchRule::signal()
            .sender(name)
            .path(prompt)
            .interface(PROMPT)
            .member("Completed"),
        REPLY,
    )?;
    let asked = connection
        .call::<_, ()>(Some(name), prompt, Some(PROMPT), "Prompt", &("",), REPLY)
        .and_then(|()| connection.wait_signal(answered, Some(ANSWER), None));
    connection.unsubscribe(answered);

    asked.map(drop)
}

/// What the app's entry in the user's wallet holds.
fn from_kwallet(
    connection: &Connection,
    service: &str,
    path: &str,
    name: &str,
) -> rune_dbus::Result<Option<Password>> {
    const INTERFACE: &str = "org.kde.KWallet";
    const INVALID: i32 = -1;

    let folder = format!("{name} Keys");
    let entry = format!("{name} Safe Storage");
    let to = (Some(service), path, Some(INTERFACE));

    let wallet: String = connection.call(to.0, to.1, to.2, "networkWallet", &(), REPLY)?;
    // KWallet lets programs in by the name they give, and has let the Electron app in by this one.
    let handle: i32 = connection.call(to.0, to.1, to.2, "open", &(&wallet, 0_i64, name), ANSWER)?;
    if handle == INVALID {
        return Err(rune_dbus::Error::TimedOut);
    }

    let has_entry: bool = connection.call(
        to.0,
        to.1,
        to.2,
        "hasEntry",
        &(handle, &folder, &entry, name),
        REPLY,
    )?;
    let password = if has_entry {
        let password: String = connection.call_with_options(
            to.0,
            to.1,
            to.2,
            "readPassword",
            &(handle, &folder, &entry, name),
            REPLY,
            None,
            true,
        )?;
        Some(Zeroizing::new(password.into_bytes())).filter(|password| !password.is_empty())
    } else {
        None
    };
    // Not forced: the wallet stays open for whoever else uses it.
    let _ = connection.call::<_, i32>(to.0, to.1, to.2, "close", &(handle, false, name), REPLY);

    Ok(password)
}
