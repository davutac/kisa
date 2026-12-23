//! Search over the cached mail, and the addresses offered while a search is typed.
//!
//! It answers from the local index and never from the server, so it is instant, works offline and
//! covers everything indexed so far.

mod senders;
mod threads;

pub(crate) use senders::clamp_sender_limit;
pub use senders::suggest_senders;
pub use threads::search_threads;

use kisa_contracts::AccountId;
use rusqlite::types::Value;

use crate::sql::to_json;

/// The values a statement built from parts binds, in the order of their numbers.
pub(crate) struct Bindings(pub Vec<Value>);

impl Bindings {
    /// The accounts are always `?1`; [`IN_ACCOUNTS`] names them.
    pub fn new(account_ids: &[AccountId]) -> Self {
        Self(vec![to_json(account_ids).into()])
    }

    /// The placeholder that stands for `value`.
    pub fn add(&mut self, value: impl Into<Value>) -> String {
        self.0.push(value.into());

        format!("?{}", self.0.len())
    }
}

pub(crate) const IN_ACCOUNTS: &str = "IN (SELECT value FROM json_each(?1))";

fn clamp_limit(limit: Option<u32>, default: usize, max: usize) -> usize {
    limit.map_or(default, |limit| {
        usize::try_from(limit).unwrap_or(max).clamp(1, max)
    })
}
