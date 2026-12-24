//! A [`KisaService`](kisa_contracts::KisaService) with sample data in memory, for drawing and
//! testing every screen without an engine, a database or a server.
//!
//! The mail is the TypeScript app's demo mailbox, so that screens of both apps compare. See
//! [`Scenario`] for the worlds to start with and [`FakeKisaService`] for the controls.

mod clock;
mod fake;
mod method;
mod preview;
mod runtime;
mod scenario;
mod service;
mod setup;
mod world;

pub use clock::{FakeClock, REFERENCE_NOW};
pub use fake::{FakeKisaService, FakeOptions};
pub use method::Method;
pub use runtime::{Call, FakeExecutor, Immediate, Job};
pub use scenario::Scenario;
