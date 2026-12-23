use std::path::Path;
use std::sync::Arc;

use kisa_contracts::{SealContext, Sealer};
use kisa_db::{
    DatabaseKey, KeyFileError, KeySealer, SealerError, database_key_path,
    load_or_create_database_key,
};
use zeroize::Zeroizing;

use crate::key_store::KeyStore;
use crate::sealer::{
    DatabaseKeyError, SealingKeyError, SecretSealer, database_exists, key_file_exists,
};

/// Where the secrets of one mailbox are opened from: this app's own key, or the Electron app's.
pub trait Vault: Send + Sync {
    /// Gets what seals and opens the secrets that go with `database`. Blocks, and may show a
    /// system prompt.
    fn unlock(&self, database: &Path) -> Result<Arc<dyn Sealer>, SealingKeyError>;
}

impl<Store: KeyStore> Vault for Store {
    fn unlock(&self, database: &Path) -> Result<Arc<dyn Sealer>, SealingKeyError> {
        Ok(Arc::new(SecretSealer::unlock(self, database)?))
    }
}

/// Seals a database's key file with any sealer.
pub struct KeyFileSealer<'a>(pub &'a dyn Sealer);

impl KeySealer for KeyFileSealer<'_> {
    fn seal(&self, plaintext: &[u8]) -> Result<Vec<u8>, SealerError> {
        Ok(self.0.seal(SealContext::DatabaseKey, plaintext)?)
    }

    fn open(&self, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, SealerError> {
        Ok(self.0.open(SealContext::DatabaseKey, sealed)?)
    }
}

/// The key of the database at `database`, made on the first start. Unlike
/// [`load_or_create_database_key`] alone, it refuses to make one for a database that exists.
pub fn database_key(sealer: &dyn Sealer, database: &Path) -> Result<DatabaseKey, DatabaseKeyError> {
    if !key_file_exists(database).map_err(KeyFileError::from)?
        && database_exists(database).map_err(KeyFileError::from)?
    {
        return Err(DatabaseKeyError::Missing);
    }

    Ok(load_or_create_database_key(
        &database_key_path(database),
        &KeyFileSealer(sealer),
    )?)
}
