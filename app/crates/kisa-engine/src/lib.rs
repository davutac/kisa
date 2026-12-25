//! Keeps each connected account's cache in step with its server, and carries out what the user
//! asks of their mail.
//!
//! [`Engine`] is the one handle to all of it. It runs a background loop for each account, each of
//! its own pace and connections, and tells the UI what changed through an
//! [`EventSink`](kisa_contracts::EventSink). What it needs of the rest of the app it asks through
//! the traits in this crate's [`ports`].
//!
//! Two kinds of lock keep an account in order: a connection lane, held for one piece of work on
//! that connection, and the account's cache turn, held for one step that writes cached copies.
//! Always take the lane first.
//!
//! Dropping the future of an operation only stops waiting for its answer. What has begun goes on to
//! its end, so that the cache and the lists never learn half of it. Only disconnecting the account
//! and quitting cut it short.

mod account;
mod actions;
mod arrivals;
mod bulk;
mod changes;
mod conversation;
mod cycle;
mod disconnect;
mod duties;
mod engine;
mod error;
mod inline_images;
mod labels;
pub mod ports;
mod progress;
mod publish;
mod reads;
mod sessions;
mod supervisor;
mod waiting;
mod worker;

pub use account::{AccountSession, CacheTurn};
pub use disconnect::SuspendedAccount;
pub use engine::{Engine, EngineOptions};
pub use error::EngineError;
pub use worker::SyncSource;
