//! The calls to Windows that the mailbox shared with the Electron app needs: opening the key that
//! app protected, and the lock that keeps two copies of it apart. Empty elsewhere.
//!
//! These are the workspace's only `unsafe` calls to Windows outside `kisa-webview`.

#![cfg(windows)]
#![allow(unsafe_code)]

mod launch_window;
mod protected;

pub use launch_window::{LaunchWindow, NamedMutex};
pub use protected::unprotect;
