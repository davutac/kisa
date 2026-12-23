//! Every screen, its state and shortcuts. Start with `README.md` beside this crate.

pub mod backend;
pub mod clock;
pub mod data;
pub mod events;
pub mod gate;
pub mod host;
pub mod hotkeys;
pub mod nav;
pub mod prefs;
pub mod root;
#[cfg(feature = "scenes")]
pub mod scenes;
pub mod ui;
pub mod undo;
pub mod windows;

pub mod account_setup;
pub mod compose;
pub mod labels;
pub mod mailbox;
mod popup;
pub mod preview;
pub mod reader;
pub mod reply;
mod rows;
pub mod scheduled;
pub mod search;
pub mod settings;
pub mod shell;
pub mod startup;
pub mod templates;
