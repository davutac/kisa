use std::path::Path;
use std::{fs, io};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde::Deserialize;

use super::ElectronSealer;
use crate::sealer::SealingKeyError;

/// Beside the folder of the database.
const LOCAL_STATE: &str = "Local State";
/// What follows is protected by Windows for this user.
const PROTECTED: &[u8] = b"DPAPI";
const KEY_BYTES: usize = 32;

/// The part of the file that is of use here.
#[derive(Deserialize)]
struct LocalState {
    os_crypt: Option<OsCrypt>,
}

#[derive(Deserialize)]
struct OsCrypt {
    encrypted_key: Option<String>,
}

/// The key in the Electron app's own folder.
pub(super) fn sealers(
    database: &Path,
) -> impl Iterator<Item = Result<Option<ElectronSealer>, SealingKeyError>> {
    std::iter::once(sealer(database))
}

fn sealer(database: &Path) -> Result<Option<ElectronSealer>, SealingKeyError> {
    let Some(folder) = database.parent().and_then(Path::parent) else {
        return Ok(None);
    };
    let state = match fs::read(folder.join(LOCAL_STATE)) {
        Ok(state) => state,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let Some(key) = serde_json::from_slice::<LocalState>(&state)
        .map_err(|_| SealingKeyError::Invalid)?
        .os_crypt
        .and_then(|os_crypt| os_crypt.encrypted_key)
    else {
        return Ok(None);
    };
    let key = BASE64_STANDARD
        .decode(key)
        .map_err(|_| SealingKeyError::Invalid)?;
    let protected = key
        .strip_prefix(PROTECTED)
        .ok_or(SealingKeyError::Invalid)?;
    let key = kisa_windows::unprotect(protected).ok_or(SealingKeyError::Unavailable)?;

    if key.len() == KEY_BYTES {
        Ok(Some(ElectronSealer::of_windows(key)))
    } else {
        Err(SealingKeyError::Invalid)
    }
}
