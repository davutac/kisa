//! The whole crate over a temporary database, with mail servers, a token endpoint, a shell and a
//! browser that are all made up. Nothing here opens a browser or leaves this computer.

#![allow(clippy::unwrap_used)]

mod accounts;
mod browser;
mod callback_page;
mod disconnect;
mod microsoft;
mod oauth;
mod password;
mod setup;
mod shell;
mod sign_ins;
mod token_endpoint;
mod world;
