//! Everything the UI can ask for, put together from the crates that do it.
//!
//! [`Kisa`] is the app without its windows: it opens the database, starts the mail engine and
//! answers [`KisaService`](kisa_contracts::KisaService). What it needs of the desktop comes in
//! through ports, and what it needs of the network through [`World`], so demo mode and tests run
//! the same code against servers in memory.

mod adapters;
mod attachments;
pub mod brands;
mod events;
mod notifications;
mod running;
mod service;
mod windows;

pub use running::World;
pub use service::{Kisa, KisaParts, LoginItem, LoginItemFailed};
