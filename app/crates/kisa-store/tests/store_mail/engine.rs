//! `kisa-mail`'s rules, against a mail server held in memory and the SQLite store the app has. They
//! are tested here and not beside the rules because `kisa-mail` knows no store.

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
