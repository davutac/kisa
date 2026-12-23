//! Message documents in web views under Rune's canvas, and the few AppKit calls Rune lacks.
//!
//! Message HTML is hostile. `kisa-html` cleans it and gives it a policy; this crate makes sure
//! that neither has to be right for a message to stay off the network:
//!
//! - page JavaScript is off, and Kisa's scripts run in a world the page cannot see;
//! - a compiled rule list blocks every remote load, or all but `https:` images once the reader
//!   allowed them ([`Images`]), and nothing is loaded before it is installed;
//! - no navigation is allowed but Kisa's own load, and pressed links are reported;
//! - every view has a data store of its own, in memory, that takes no cookies, and a document has
//!   no address, so no referrer is sent.
//!
//! All unsafe code of the app that concerns AppKit and WebKit is in this crate.
#![deny(unsafe_code, unsafe_op_in_unsafe_fn)]

pub mod appkit;
mod document;
mod event;
#[cfg(any(windows, test))]
mod gate;
#[cfg(not(target_os = "macos"))]
mod hosted;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod keys;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
mod main_thread;
mod rules;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod scroll;
mod snapshot;
mod source;
mod stand_in;
mod state;
mod view;
#[cfg(windows)]
mod windows;

pub use document::{Appearance, Document, Images, Script, ScriptError, ScriptValue};
pub use event::{Event, Failure, Link};
pub use rules::content_rules;
pub use snapshot::{Area, Snapshot};
pub use view::{MIN_HEIGHT, MessageView};

/// What the user can install where messages fail as [`Failure::Unsupported`]. macOS always has it.
pub const WEB_VIEW: &str = if cfg!(windows) {
    "Microsoft's WebView2 Runtime"
} else if cfg!(target_os = "linux") {
    "WebKitGTK 4.1"
} else {
    "WebKit"
};

/// Whether this platform can show messages.
pub const fn is_supported() -> bool {
    cfg!(any(target_os = "linux", target_os = "macos", windows))
}

/// Where the compiled rule lists are kept. They hold Kisa's rules only, nothing about mail. Call it
/// before the first view is made; without it WebKit uses a folder of its own in the user's Library.
pub fn set_rules_directory(directory: impl Into<std::path::PathBuf>) {
    #[cfg(target_os = "macos")]
    macos::set_rules_directory(directory.into());
    #[cfg(target_os = "linux")]
    linux::set_rules_directory(directory.into());
    #[cfg(windows)]
    windows::set_rules_directory(directory.into());
}

/// How this crate gets back to the main thread, where it draws and reports, once something arrived
/// on another one. `run` is given jobs from any thread, and has to run them there in that order, as
/// `AppHandle::update` does. Needed before the first view, except on macOS.
pub fn set_main_thread(
    run: impl Fn(Box<dyn FnOnce(&mut rune::Tx) + Send>) + Send + Sync + 'static,
) {
    main_thread::set(run);
}

/// Makes sure that Rune's windows can hold messages. Call it before the app opens its first one.
pub fn make_room_for_messages() {
    #[cfg(windows)]
    windows::make_room_for_pages();
}

/// Gets ready for messages of this look, so that the first need not wait for the rule lists or for
/// WebKit. Call it on the main thread once the app runs. It does nothing in a headless run.
pub fn prepare(appearance: Appearance) {
    #[cfg(target_os = "linux")]
    if !rune::is_headless() {
        linux::start(appearance);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = appearance;
    #[cfg(target_os = "macos")]
    if !rune::is_headless() {
        macos::prepare();
    }
    #[cfg(windows)]
    if !rune::is_headless() {
        windows::start();
    }
}
