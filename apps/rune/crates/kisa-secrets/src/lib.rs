//! Seals credentials and the database key with a key kept in the OS credential store.
//!
//! One random sealing key lives in the credential store. Everything else that is secret, the
//! database's key and each account's sign-in, is encrypted with it and kept on disk, so a row and
//! its credential are written in one transaction.
//!
//! The key is the only way back to the user's mail, so it is made only where there is nothing yet
//! to open. See [`SecretSealer::unlock`].
//!
//! A mailbox shared with the Electron app is the exception: its secrets are sealed as that app seals
//! them, by [`ElectronSealer`]. A [`Vault`] is either.
//!
//! Unlocking the sealer blocks and may show a system prompt: never on the UI thread.

mod blob;
mod electron;
mod key_store;
mod sealer;
mod sign_in;
mod unavailable;
mod vault;

pub use electron::{ElectronSealer, ElectronVault};
pub use key_store::{KeyStore, KeyStoreUnavailable, MemoryKeyStore, SystemKeyStore};
pub use sealer::{DatabaseKeyError, SealingKeyError, SecretSealer};
pub use sign_in::SignIn;
pub use unavailable::{credential_storage_message, linux_credential_storage_message};
pub use vault::{KeyFileSealer, Vault, database_key};
