//! Hands every event to everyone who listens, in the order they were sent.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kisa_contracts::{
    EventSink, IndexProgress, IndexStatus, KisaEvent, NativeProgress, ShellPort, Subscription,
};
use kisa_shared::index_progress::overall_index_ratio;

type Sinks = Vec<(u64, Arc<dyn EventSink>)>;

pub struct Events {
    /// Held while an event is handed out, which keeps events in order across threads.
    sinks: Arc<Mutex<(u64, Sinks)>>,
    shell: Arc<dyn ShellPort>,
}

impl Events {
    pub fn new(shell: Arc<dyn ShellPort>) -> Self {
        Self {
            sinks: Arc::default(),
            shell,
        }
    }

    pub fn subscribe(&self, sink: Arc<dyn EventSink>) -> Subscription {
        let id = {
            let (last_id, sinks) = &mut *lock(&self.sinks);
            *last_id += 1;
            sinks.push((*last_id, sink));

            *last_id
        };
        let sinks = Arc::downgrade(&self.sinks);

        Subscription::new(move || {
            if let Some(sinks) = sinks.upgrade() {
                lock(&sinks).1.retain(|(other, _)| *other != id);
            }
        })
    }
}

fn lock(sinks: &Mutex<(u64, Sinks)>) -> MutexGuard<'_, (u64, Sinks)> {
    sinks.lock().unwrap_or_else(PoisonError::into_inner)
}

impl EventSink for Events {
    fn send(&self, event: KisaEvent) {
        let (_, sinks) = &*lock(&self.sinks);

        if let KisaEvent::IndexProgressChanged(progress) = &event {
            self.shell.set_index_progress(native_progress(progress));
        }

        for (_, sink) in sinks {
            sink.send(event.clone());
        }
    }
}

/// One value for all accounts being indexed, each counting by how much mail it has.
fn native_progress(progress: &[IndexProgress]) -> NativeProgress {
    let running: Vec<_> = progress
        .iter()
        .filter(|entry| entry.status == IndexStatus::Running)
        .collect();

    if running.is_empty() {
        return NativeProgress::Hidden;
    }

    overall_index_ratio(running).map_or(NativeProgress::Indeterminate, NativeProgress::Ratio)
}
