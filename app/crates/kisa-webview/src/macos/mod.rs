//! The WebKit side. All of it runs on the main thread.
#![allow(unsafe_code)]

mod delegate;
mod page;
mod pixels;
mod rule_lists;
mod values;
mod web_view;

pub(crate) use page::Page;

/// See [`crate::set_rules_directory`].
pub(crate) fn set_rules_directory(directory: std::path::PathBuf) {
    rule_lists::set_directory(directory);
}

/// Compiles both rule lists ahead of the first message.
pub(crate) fn prepare() {
    if let Some(mtm) = objc2::MainThreadMarker::new() {
        for images in [
            crate::document::Images::Blocked,
            crate::document::Images::AllowedOverHttps,
        ] {
            rule_lists::with(images, mtm, drop);
        }
    }
}
