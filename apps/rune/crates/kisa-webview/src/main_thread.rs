//! The way back to the thread that draws, for what arrives on another one.

use std::sync::OnceLock;

use rune::Tx;

type Job = Box<dyn FnOnce(&mut Tx) + Send>;

static RUN: OnceLock<Box<dyn Fn(Job) + Send + Sync>> = OnceLock::new();

/// See [`crate::set_main_thread`].
pub(crate) fn set(run: impl Fn(Job) + Send + Sync + 'static) {
    let _ = RUN.set(Box::new(run));
}

/// Jobs run in the order they were given. Without a way there they are dropped.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) fn on_main(job: impl FnOnce(&mut Tx) + Send + 'static) {
    if let Some(run) = RUN.get() {
        run(Box::new(job));
    }
}
