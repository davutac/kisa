//! `kisa-mail`'s own mail server and account, with the SQLite store in place of its cache in
//! memory.

pub mod database;
#[path = "../../../../kisa-mail/tests/support/fake_server/mod.rs"]
pub mod fake_server;
#[path = "../../../../kisa-mail/tests/support/harness.rs"]
pub mod harness;
/// Named as the module it stands in for: the harness and the engine's tests import it so.
#[path = "sqlite_store.rs"]
pub mod memory_store;
