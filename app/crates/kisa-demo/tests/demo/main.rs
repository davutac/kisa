//! Demo mode's servers, read by the engine's own sync rules into a cache in memory.

mod failures;
mod mailbox;
mod profile;
mod servers;
mod support;

/// The cache kisa-mail's own tests run against, which keeps the rules the SQLite store keeps.
#[path = "../../../kisa-mail/tests/support/memory_store/mod.rs"]
#[allow(dead_code)]
mod memory_store;
