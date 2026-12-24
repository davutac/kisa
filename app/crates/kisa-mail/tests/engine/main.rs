//! The engine's rules against a mail server and a cache held in memory: what the desktop app's
//! `mail-engine-*` tests check, except what only its SQLite store does.

#[path = "../support/mod.rs"]
mod support;

mod convergence;
mod drift;
mod failed_pass;
mod flags;
mod hidden_mail;
mod labels;
mod missing_roles;
mod mutations;
mod sync;
mod trashed_conversation;
mod watch;
