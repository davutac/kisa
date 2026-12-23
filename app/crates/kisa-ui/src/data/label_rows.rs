//! The user's labels as the sidebar, the breadcrumb and the pickers show them: merged by name across
//! accounts, and nested by the `/` in their paths.

use super::label_names;
use super::labels::{Labels, Status, label_key};
use kisa_contracts::{AccountId, Label, LabelColor, LabelKind};
use kisa_text::collate::Collation;
use std::collections::{HashMap, HashSet};

/// One label of a scope. Accounts that have one of the same name share it.
#[derive(Clone, Debug, PartialEq)]
pub struct LabelItem {
    pub account_ids: Vec<AccountId>,
    /// None when the accounts disagree.
    pub color: Option<LabelColor>,
    pub key: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LabelRow {
    pub depth: usize,
    pub item: LabelItem,
    /// The path below its parent's row, or all of it at the top.
    pub name: String,
}

/// The labels of some accounts, by name.
pub fn items(labels: &Labels, account_ids: &[AccountId], order: &Collation) -> Vec<LabelItem> {
    merged(account_ids.iter().map(|id| (id, labels.of(id))), order)
}

/// The rows of one account.
pub(super) fn of_account(
    account_id: &AccountId,
    labels: &[Label],
    order: &Collation,
) -> Vec<LabelRow> {
    rows(&merged([(account_id, labels)], order), order)
}

fn merged<'a>(
    accounts: impl IntoIterator<Item = (&'a AccountId, &'a [Label])>,
    order: &Collation,
) -> Vec<LabelItem> {
    let mut items: Vec<LabelItem> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut disagree: Vec<usize> = Vec::new();

    for (account_id, labels) in accounts {
        for label in labels {
            let key = label_key(&label.name);
            if label.kind != LabelKind::User || key.is_empty() {
                continue;
            }
            let Some(&index) = at.get(&key) else {
                at.insert(key.clone(), items.len());
                items.push(LabelItem {
                    account_ids: vec![account_id.clone()],
                    color: label.color.clone(),
                    key,
                    name: label.name.clone(),
                });
                continue;
            };
            if !items[index].account_ids.contains(account_id) {
                items[index].account_ids.push(account_id.clone());
            }
            if items[index].color != label.color {
                disagree.push(index);
            }
        }
    }
    for index in disagree {
        items[index].color = None;
    }
    items.sort_by(|one, other| label_names::compare(order, &one.name, &other.name));
    items
}

/// Nests labels by their paths, depth first. One whose parent is not a label itself hangs from the
/// nearest that is and keeps the rest of its path, so `Work/Clients` alone reads `Work/Clients`.
pub fn rows(items: &[LabelItem], order: &Collation) -> Vec<LabelRow> {
    let keys: HashSet<&str> = items.iter().map(|item| item.key.as_str()).collect();
    let mut children: HashMap<Option<&str>, Vec<(usize, String)>> = HashMap::new();
    for (index, item) in items.iter().enumerate() {
        let (parent, name) = parent(&keys, item);
        children.entry(parent).or_default().push((index, name));
    }
    for siblings in children.values_mut() {
        siblings.sort_by(|(_, one), (_, other)| label_names::compare(order, one, other));
    }

    let mut rows = Vec::with_capacity(items.len());
    let mut waiting: Vec<(usize, usize, String)> = Vec::new();
    // Taken from the end, so the first of the siblings goes in last.
    let unfold = |children: Vec<(usize, String)>, depth: usize| {
        children
            .into_iter()
            .rev()
            .map(move |(index, name)| (depth, index, name))
    };
    waiting.extend(unfold(children.remove(&None).unwrap_or_default(), 0));
    while let Some((depth, index, name)) = waiting.pop() {
        rows.push(LabelRow {
            depth,
            item: items[index].clone(),
            name,
        });
        let nested = children.remove(&Some(items[index].key.as_str()));
        waiting.extend(unfold(nested.unwrap_or_default(), depth + 1));
    }
    rows
}

fn parent<'a>(keys: &HashSet<&'a str>, item: &LabelItem) -> (Option<&'a str>, String) {
    for (at, _) in item.name.rmatch_indices('/') {
        let key = label_key(&item.name[..at]);
        if key == item.key {
            continue;
        }
        if let Some(parent) = keys.get(key.as_str()) {
            return (Some(parent), item.name[at + 1..].to_owned());
        }
    }
    (None, item.name.clone())
}

/// Whether a label is known to be gone from every one of these accounts. While a catalog loads, or
/// after it failed to, the answer is no, so a slow read never moves the reader somewhere else.
pub fn is_missing(labels: &Labels, label: &str, account_ids: &[AccountId]) -> bool {
    let key = label_key(label);
    account_ids.iter().all(|account_id| {
        labels.status(account_id) == Some(Status::Ready) && !labels.has_user_label(account_id, &key)
    })
}
