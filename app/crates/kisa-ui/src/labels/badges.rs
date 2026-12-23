//! The labels of one conversation, in a row of the list or over the open conversation.

use super::badge::Badge;
use crate::data::label_names::{SENT, STARRED, UNREAD, display, is_system, sort_names};
use crate::data::labels::{label_key, name_order};
use crate::ui::Ui;
use crate::windows::WindowId;
use kisa_contracts::{AccountId, AccountSettings};
use kisa_kit::Look;
use kisa_kit::ui::badge::count;
use rune::{El, row};

/// How many a row of the list has room for.
const COMPACT: usize = 2;

/// Whose labels, and where they are shown.
pub struct Badges<'a> {
    /// The key of the row or card they are in; theirs begin with it.
    pub key: &'a str,
    pub account_id: &'a AccountId,
    /// As the conversation carries them.
    pub labels: &'a [String],
    /// A label that the place already implies, such as the one whose mail is listed.
    pub omit: Option<&'a str>,
}

/// For a row of the list: two badges at the most and how many more there are. `None` when there is
/// nothing to show.
pub fn badges(ui: &Ui, win: WindowId, look: Look, of: &Badges<'_>) -> Option<El> {
    let mut shown = visible(ui, of);
    // The row shows these three as its dot, its star and its paper plane.
    shown.retain(|label| ![UNREAD, STARRED, SENT].contains(&label.as_str()));
    if shown.is_empty() {
        return None;
    }
    let more = shown.len().saturating_sub(COMPACT);
    shown.truncate(COMPACT);
    let mut group = row()
        .items_center()
        .gap(4.0)
        .min_w(0.0)
        .max_w_frac(0.42)
        .children(shown.iter().map(|label| {
            Badge::new(format!("{}-{label}", of.key), display(label))
                .color(ui.data.labels.color(of.account_id, label))
                .shrink()
                .build(ui, win, look)
        }));
    if more > 0 {
        let plural = if more == 1 { "label" } else { "labels" };
        group = group.child(
            count(look, format!("+{more}"))
                .role("text")
                .label(format!("{more} more {plural}")),
        );
    }
    Some(group)
}

/// The labels to show, in order. System labels only where the account's setting asks for them.
pub(super) fn visible(ui: &Ui, of: &Badges<'_>) -> Vec<String> {
    let shows_system = shows_system_labels(ui, of.account_id);
    let mut labels: Vec<String> = of
        .labels
        .iter()
        .filter(|label| shows_system || !is_system(label))
        .filter(|label| !of.omit.is_some_and(|omit| is_same(label, omit)))
        .cloned()
        .collect();
    if labels.len() > 1 {
        sort_names(&name_order(ui), &mut labels);
    }
    labels
}

/// `account_settings.of` would copy the account's signature for every row.
fn shows_system_labels(ui: &Ui, account_id: &AccountId) -> bool {
    ui.data
        .account_settings
        .stored()
        .iter()
        .find(|settings| settings.account_id == *account_id)
        .map_or_else(
            || AccountSettings::defaults(account_id.clone()).show_system_labels,
            |settings| settings.show_system_labels,
        )
}

/// A label's place spans accounts whose names differ only in case. A system id is only itself.
fn is_same(label: &str, omitted: &str) -> bool {
    label == omitted
        || (!is_system(label) && !is_system(omitted) && label_key(label) == label_key(omitted))
}
