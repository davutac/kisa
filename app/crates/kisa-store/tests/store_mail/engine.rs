//! The engine's rules, held against the SQLite store. The tests are `kisa-mail`'s own, which run
//! there against a cache in memory; here the same files run against the real one, behind the same
//! test methods. Whatever the two caches do differently fails here.

#[path = "../../../kisa-mail/tests/engine/convergence/mod.rs"]
mod convergence;
#[path = "../../../kisa-mail/tests/engine/drift.rs"]
mod drift;
#[path = "../../../kisa-mail/tests/engine/failed_pass.rs"]
mod failed_pass;
#[path = "../../../kisa-mail/tests/engine/flags.rs"]
mod flags;
#[path = "../../../kisa-mail/tests/engine/hidden_mail.rs"]
mod hidden_mail;
#[path = "../../../kisa-mail/tests/engine/labels.rs"]
mod labels;
#[path = "../../../kisa-mail/tests/engine/missing_roles.rs"]
mod missing_roles;
#[path = "../../../kisa-mail/tests/engine/mutations.rs"]
mod mutations;
#[path = "../../../kisa-mail/tests/engine/sync.rs"]
mod sync;
#[path = "../../../kisa-mail/tests/engine/trashed_conversation.rs"]
mod trashed_conversation;
#[path = "../../../kisa-mail/tests/engine/watch.rs"]
mod watch;
