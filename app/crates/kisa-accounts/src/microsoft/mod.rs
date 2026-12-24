//! Sign-in for Microsoft mailboxes (Outlook.com, Microsoft 365), which take no passwords from mail
//! apps.
//!
//! This is the authorization-code flow for native apps (RFC 8252) with PKCE (RFC 7636): the
//! system browser shows Microsoft's sign-in page, which redirects to a one-time listener on the
//! loopback interface ([`redirect`]), and the code it brings is exchanged for tokens ([`oauth`]).
//! [`account`] adds the rules for the mailbox itself.

pub(crate) mod account;
pub(crate) mod callback_page;
mod client_id;
pub(crate) mod oauth;
mod redirect;

pub use client_id::MicrosoftClientId;
pub use oauth::MicrosoftOauth;
