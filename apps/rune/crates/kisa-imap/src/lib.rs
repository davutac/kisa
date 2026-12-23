//! Kisa's IMAP client: the port in [`kisa_mail::session`] over real connections.
//!
//! [`NetImapConnector`] is all other crates use. Below it, from the wire up:
//!
//! - `framing` cuts what arrives into whole responses, within limits;
//! - `wire` and `response` read their values, `envelope`, `structure` and `parameters` those of
//!   a message;
//! - `command` writes commands, `connection` runs one and reads up to its end;
//! - `sign_in`, `connector` and `session` do what the mail engine asks for.
//!
//! Everything a server sends is hostile input: sizes, counts and nesting are bounded, and
//! nothing it sends can panic. What a server says never reaches an error or a log.

mod command;
mod connection;
mod connector;
mod envelope;
mod failure;
mod fetch;
mod framing;
mod js_date;
mod limits;
mod mailbox_name;
mod namespace;
mod parameters;
mod response;
mod roles;
mod session;
mod sign_in;
mod special_use_names;
mod structure;
mod transport;
mod uid_set;
mod wire;

#[cfg(test)]
mod tests;

pub use connector::NetImapConnector;
