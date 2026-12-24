//! Everything this crate logs while a test runs.

use std::fmt::Write as _;
use std::sync::{Arc, Mutex};

use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::subscriber::DefaultGuard;
use tracing::{Event, Metadata, Subscriber};

pub struct Log {
    text: Arc<Mutex<String>>,
    _recording: DefaultGuard,
}

impl Log {
    pub fn text(&self) -> String {
        self.text.lock().expect("the log is not poisoned").clone()
    }
}

/// Records on this thread until the log is dropped.
pub fn record() -> Log {
    let text = Arc::new(Mutex::new(String::new()));
    let recording = tracing::subscriber::set_default(Recorder(text.clone()));

    Log {
        text,
        _recording: recording,
    }
}

struct Recorder(Arc<Mutex<String>>);

impl Subscriber for Recorder {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut text = self.0.lock().expect("the log is not poisoned");
        event.record(&mut Line(&mut text));
        text.push('\n');
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

struct Line<'a>(&'a mut String);

impl Visit for Line<'_> {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        let _ = write!(self.0, "{}={value:?} ", field.name());
    }
}
