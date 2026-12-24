//! Splash, closing overlay and login screen.
//!
//! What stands in the window before there is a mailbox, and over it when the
//! app is leaving. [`splash`] and [`closing`] are plain functions; [`Login`]
//! keeps the floating tiles, and wants [`Login::poll`] called from the window's
//! poll for as long as it shows.

mod closing;
mod login;
mod notice;
mod physics;
mod splash;
mod tiles;

pub use closing::closing;
pub use login::{Login, login};
pub use physics::Dice;
pub use splash::splash;
pub use tiles::Tiles;
