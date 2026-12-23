//! Connecting accounts, opening their sign-ins, and taking them away again.
//!
//! - [`AccountSignIns`] opens an account's stored sign-in for a connection about to be made, and
//!   renews Microsoft's access tokens. It needs nothing of the engine, which is built on it.
//! - [`Accounts`] lists, orders, renames and disconnects accounts, and saves new ones. What other
//!   parts of the app keep for an account it reaches through [`AccountOwners`].
//! - [`AccountSetups`] opens the Add account window and signs in for it.
//!
//! Secrets: an app password arrives once, by value, from the Add account window. It and a
//! Microsoft refresh token are written only as a blob sealed for their account; an access token is
//! never written. None of them, and nothing a server or Microsoft said, is part of an error or a
//! log line: every failure here is one of the fixed texts in `messages`.

mod accounts;
mod disconnect;
mod messages;
mod microsoft;
mod password;
mod rows;
mod setup;
mod sign_ins;
mod verify;

pub use accounts::{Accounts, AccountsParts, add_sample_account};
pub use disconnect::{AccountOwners, WorkSuspension};
pub use microsoft::{MicrosoftClientId, MicrosoftOauth};
pub use setup::{AccountSetups, AccountSetupsParts};
pub use sign_ins::AccountSignIns;

#[cfg(test)]
mod tests;
