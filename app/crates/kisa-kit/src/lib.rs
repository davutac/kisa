//! Kisa's look: tokens, motion, icons and interface primitives over Rune.
//!
//! README.md in this crate holds the measured recipes and the traps. In short:
//! every window's view returns [`window_root`], which stops Rune animating by
//! default, and whatever does animate goes through a helper from [`island`],
//! [`popup`], [`collapse`] or [`glide`] on a curve from [`Motion`].

pub mod collapse;
pub mod font;
pub mod fonts;
pub mod glide;
pub mod icons;
pub mod island;
pub mod look;
pub mod motion;
pub mod paint;
pub mod popup;
pub mod scroll_fade;
pub mod spinner;
pub mod theme;
pub mod ui;
pub mod window;

pub use look::Look;
pub use motion::{Mode, Motion};
pub use theme::Theme;
pub use window::window_root;
