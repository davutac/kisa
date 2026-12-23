//! The attachment window: one file someone sent, over one
//! `AttachmentPreviewService`.
//!
//! The file is hostile input. It is only decoded, as an image or by the system's
//! PDF renderer, off the UI thread; nothing in it runs, and nothing here keeps
//! or logs its bytes or its name.
//!
//! - [`state`]: the file, loading and saving
//! - [`pages`]: which PDF pages are drawn, and how large
//! - [`classic_bar`]: the scroll bar that always shows

pub(crate) mod classic_bar;
mod pages;
mod state;
mod view;

pub use state::{Change, Post, Preview};
pub use view::view;

/// The size the window opens at.
pub const SIZE: (f32, f32) = (920.0, 760.0);
