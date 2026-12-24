//! Recovery key export and database import that survive a crash at every step.
//!
//! An import copies the chosen database beside the current one, proves that it opens and makes it
//! fit for this app, then records it in a manifest. The next start swaps it in. The user's current
//! database, its key and its log are backed up whole before the first of them is touched, and the
//! manifest says how far that got, so whatever a crash or a power cut leaves behind is either
//! carried on or put back.
//!
//! No path or file name leaves this crate but the names of the two files the user chose.

mod activation;
mod dialogs;
mod files;
mod import;
mod manifest;
mod prepare;
mod recovery_key;
mod staging;
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;

pub use activation::{Activation, ActivationError};
pub use import::{DatabaseImport, DatabaseImportOptions};
pub use recovery_key::export_recovery_key;
