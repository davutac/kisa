//! Demo mode: four made-up accounts on mail servers that live in memory, in a profile of its own.
//!
//! The real mail engine runs against these servers through the ports in `kisa-mail`, so nothing of
//! the user's is read and nothing reaches a network. See `docs/architecture/demo-mode.md`.
//!
//! [`Demo::start`] gives the accounts and their servers, and [`DemoProfile::enter`] the directory
//! the run keeps its files in. What demo mode refuses to do it refuses with
//! [`DEMO_MODE_REFUSAL`].
//!
//! The servers also stand in for real ones in the engine's tests, which build them with
//! [`MemoryServer::new`], change them as another mail client would, and make them fail: see
//! [`MemoryServer::fail_commands`], [`MemoryServer::on_command`] and
//! [`MemoryServer::hold_commands`].

mod profile;
mod sample;
pub mod server;

pub use kisa_contracts::DEMO_MODE_REFUSAL;
pub use profile::{DemoProfile, DemoProfileError};
pub use sample::{Demo, DemoAccount, placeholder_password};
pub use server::{MemoryServer, MemoryServers};
