//! The engine through its public handle, on the real encrypted store and the demo's mail servers.
//!
//! The rules it runs by (sync, repair, actions, labels, waiting on a server) have their own tests
//! in kisa-mail, which kisa-store runs on the same store. These cover what the engine adds: loops,
//! connections, turns, events, notifications, and accounts coming and going.

mod actions;
mod arrivals;
mod bulk;
mod changes;
mod convergence;
mod conversation;
mod disconnect;
mod labels;
mod lifecycle;
mod support;
mod turns;
mod waiting;
