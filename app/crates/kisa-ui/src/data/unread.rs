//! Unread counts for the sidebar: each scope's Inbox and Spam, and each label.
//!
//! The engine counts in its cache, which is not free. So a burst of changes, such as the first sync
//! sends, costs one read at once and one after it, half a second later. Counts follow the cache, not
//! the pending changes: a refused action never moves them.

use super::labels::label_key;
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{AccountId, ThreadListChange, UnreadCounts, UnreadLabels};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

const BURST_GAP: Duration = Duration::from_millis(500);

/// All accounts together, or one.
type Scope = Option<AccountId>;

#[derive(Default)]
struct Coalesced {
    is_reading: bool,
    is_stale: bool,
}

#[derive(Default)]
struct ScopeCounts {
    counts: UnreadCounts,
    read: Coalesced,
    /// The accounts the count is of. An answer about others is dropped.
    accounts: Vec<AccountId>,
}

#[derive(Default)]
pub struct Unread {
    scopes: HashMap<Scope, ScopeCounts>,
    by_account: HashMap<AccountId, u64>,
    by_label: HashMap<(AccountId, String), u64>,
    labels_read: Coalesced,
}

impl Unread {
    /// Unread conversations in a scope's Inbox and its Spam. `None` is every account.
    pub fn counts(&self, account_id: Option<&AccountId>) -> UnreadCounts {
        self.scopes
            .get(&account_id.cloned())
            .map(|scope| scope.counts)
            .unwrap_or_default()
    }

    /// Unread conversations with any label of the user's, each counted once.
    pub fn labeled(&self, account_id: &AccountId) -> u64 {
        self.by_account.get(account_id).copied().unwrap_or(0)
    }

    /// Unread conversations a label's place lists.
    pub fn label(&self, account_id: &AccountId, label: &str) -> u64 {
        self.by_label
            .get(&(account_id.clone(), label_key(label)))
            .copied()
            .unwrap_or(0)
    }
}

pub(super) fn accounts_changed(ui: &mut Ui) {
    let ids = ui.data.accounts.ids();
    let scopes: HashSet<Scope> = std::iter::once(None)
        .chain(ids.iter().cloned().map(Some))
        .collect();
    let unread = &mut ui.data.unread;
    unread.scopes.retain(|scope, _| scopes.contains(scope));
    unread.by_account.retain(|id, _| ids.contains(id));
    unread.by_label.retain(|(id, _), _| ids.contains(id));

    for scope in scopes {
        let accounts = scope
            .as_ref()
            .map_or_else(|| ids.clone(), |account_id| vec![account_id.clone()]);
        let entry = ui.data.unread.scopes.entry(scope.clone()).or_default();
        if entry.accounts == accounts {
            continue;
        }
        entry.accounts = accounts;
        entry.counts = UnreadCounts::default();
        request_scope(ui, scope);
    }
    request_labels(ui);
}

pub(crate) fn threads_changed(ui: &mut Ui, changes: &[ThreadListChange]) {
    let changed: HashSet<&AccountId> = changes
        .iter()
        .map(|change| match change {
            ThreadListChange::Upsert(thread) => &thread.account_id,
            ThreadListChange::Remove(key) => &key.account_id,
        })
        .collect();
    let scopes: Vec<Scope> = ui
        .data
        .unread
        .scopes
        .iter()
        .filter(|(_, scope)| scope.accounts.iter().any(|id| changed.contains(id)))
        .map(|(scope, _)| scope.clone())
        .collect();
    if scopes.is_empty() {
        return;
    }
    for scope in scopes {
        request_scope(ui, scope);
    }
    request_labels(ui);
}

fn request_scope(ui: &mut Ui, scope: Scope) {
    let Some(entry) = ui.data.unread.scopes.get_mut(&scope) else {
        return;
    };
    if entry.accounts.is_empty() {
        return;
    }
    if entry.read.is_reading {
        entry.read.is_stale = true;
        return;
    }
    entry.read.is_reading = true;
    read_scope(ui, scope);
}

fn read_scope(ui: &mut Ui, scope: Scope) {
    let Some(entry) = ui.data.unread.scopes.get_mut(&scope) else {
        return;
    };
    entry.read.is_stale = false;
    let accounts = entry.accounts.clone();
    let asked = accounts.clone();
    ui.ask(
        MAIN,
        |service, done| service.unread_counts(asked, done),
        move |ui, reply, tx| {
            let Some(entry) = ui.data.unread.scopes.get_mut(&scope) else {
                return;
            };
            let before = entry.counts;
            if entry.accounts != accounts {
                entry.read.is_stale = true;
            } else if let Ok(counts) = reply {
                entry.counts = counts;
            }
            if entry.counts == before {
                tx.live_only();
            } else {
                // A count that comes or goes fades.
                tx.animated();
            }
            if entry.read.is_stale {
                ui.after(MAIN, BURST_GAP, move |ui, tx| {
                    tx.live_only();
                    read_scope(ui, scope);
                });
            } else {
                entry.read.is_reading = false;
            }
        },
    );
}

fn request_labels(ui: &mut Ui) {
    let read = &mut ui.data.unread.labels_read;
    if read.is_reading {
        read.is_stale = true;
        return;
    }
    if !ui.data.accounts.is_empty() {
        ui.data.unread.labels_read.is_reading = true;
        read_labels(ui);
    }
}

fn read_labels(ui: &mut Ui) {
    ui.data.unread.labels_read.is_stale = false;
    let accounts = ui.data.accounts.ids();
    ui.ask(
        MAIN,
        |service, done| service.unread_labels(accounts, done),
        |ui, reply, tx| {
            if reply.is_ok_and(|counts| set_labels(ui, counts)) {
                tx.animated();
            } else {
                tx.live_only();
            }
            let read = &mut ui.data.unread.labels_read;
            if read.is_stale {
                ui.after(MAIN, BURST_GAP, |ui, tx| {
                    tx.live_only();
                    read_labels(ui);
                });
            } else {
                read.is_reading = false;
            }
        },
    );
}

/// Returns whether a count is another one now.
fn set_labels(ui: &mut Ui, counts: UnreadLabels) -> bool {
    let connected = |id: &AccountId| ui.data.accounts.contains(id);
    let mut by_label: HashMap<_, u64> = HashMap::new();
    for label in counts.labels {
        if connected(&label.account_id) {
            // Paths that differ only in case are one label to the catalog.
            *by_label
                .entry((label.account_id, label_key(&label.label)))
                .or_default() += u64::from(label.count);
        }
    }
    let by_account: HashMap<_, u64> = counts
        .accounts
        .into_iter()
        .filter(|account| connected(&account.account_id))
        .map(|account| (account.account_id, u64::from(account.count)))
        .collect();
    let unread = &mut ui.data.unread;
    let is_changed = unread.by_label != by_label || unread.by_account != by_account;
    unread.by_label = by_label;
    unread.by_account = by_account;
    is_changed
}
