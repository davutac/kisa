//! Uploads waiting to be saved with a signature.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use kisa_contracts::{SignatureStageId, WindowId};
use tokio::time::Instant;

const KEPT_FOR: Duration = Duration::from_mins(30);
const MAX_PER_WINDOW: usize = 12;

pub(super) struct Staged {
    pub id: SignatureStageId,
    pub owner: WindowId,
    pub filename: String,
    pub source: Arc<[u8]>,
    pub at: Instant,
}

/// Only the window that uploaded an image can use it.
#[derive(Default)]
pub(super) struct Staging(Mutex<Vec<Arc<Staged>>>);

impl Staging {
    /// Oldest first, without those that expired.
    fn current(&self) -> MutexGuard<'_, Vec<Arc<Staged>>> {
        let mut entries = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        entries.retain(|entry| entry.at.elapsed() <= KEPT_FOR);
        entries
    }

    pub fn add(&self, staged: Staged) {
        let mut entries = self.current();
        let owned = |entry: &Arc<Staged>| entry.owner == staged.owner;

        if entries.iter().filter(|entry| owned(entry)).count() >= MAX_PER_WINDOW
            && let Some(oldest) = entries.iter().position(owned)
        {
            entries.remove(oldest);
        }

        entries.push(Arc::new(staged));
    }

    pub fn get(&self, owner: WindowId, id: &SignatureStageId) -> Option<Arc<Staged>> {
        self.current()
            .iter()
            .find(|entry| entry.owner == owner && entry.id == *id)
            .cloned()
    }

    pub fn remove(&self, id: &SignatureStageId) {
        self.current().retain(|entry| entry.id != *id);
    }

    pub fn release(&self, owner: WindowId) {
        self.current().retain(|entry| entry.owner != owner);
    }
}
