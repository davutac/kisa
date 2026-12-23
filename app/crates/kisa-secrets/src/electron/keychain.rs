use std::path::Path;

use rune_shell::credentials::{CredentialError, Credentials};

use super::{APP_NAMES, ElectronSealer};
use crate::sealer::SealingKeyError;

/// The Electron app's items in the Keychain. macOS asks the user first, because they are another
/// app's.
pub(super) fn sealers(
    _: &Path,
) -> impl Iterator<Item = Result<Option<ElectronSealer>, SealingKeyError>> {
    let credentials = Credentials::system();

    APP_NAMES.into_iter().map(move |name| {
        // Rune's stand-in for headless runs holds nothing.
        if !credentials.is_persistent() {
            return Err(SealingKeyError::Unavailable);
        }

        let found = credentials
            .read_account(&format!("{name} Safe Storage"), &format!("{name} Key"))
            .map_err(|error| match error {
                CredentialError::Denied => SealingKeyError::Refused,
                // Their text is a system status, and says nothing to the user.
                _ => SealingKeyError::Unavailable,
            })?;

        Ok(found.map(|found| ElectronSealer::of_macos(found.secret())))
    })
}
