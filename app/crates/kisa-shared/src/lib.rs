//! Pure helpers shared by the engine and the UI: signatures, template variables, colours, presets, dates.
//!
//! No I/O and no clock: a function that depends on the time takes it.

pub mod ai_instructions;
pub mod attachment;
pub mod dates;
pub mod index_progress;
pub mod label_color;
pub mod mail_servers;
pub mod places;
pub mod schedule;
pub mod sender_trust;
pub mod signature;
pub mod subject;
pub mod template;
