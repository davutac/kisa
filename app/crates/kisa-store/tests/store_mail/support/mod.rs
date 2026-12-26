//! A mail server held in memory, an account on it, and the SQLite store its mail is cached in.

pub mod database;
pub mod fake_server;
pub mod harness;
pub mod sqlite_store;
