//! An account's labels, behind one row that starts closed, so that a long list never pushes the
//! accounts below it out of reach.

use super::accounts::is_in_scope;
use super::favorites::{hold_place, starred_row, tag};
use super::row::{Art, NESTED, Row, chevron, panel, unread_badge, with_unread};
use crate::data::label_rows;
use crate::data::labels::name_order;
use crate::nav::{self, Target};
use crate::prefs::FavoriteLabel;
use crate::ui::Ui;
use kisa_contracts::{AccountId, MailboxPlace};
use kisa_kit::Look;
use kisa_kit::icons::lucide::TAGS;
use rune::{Cx, El, Tx, col};

/// Labels stand one step in from the Labels row, and each level below one step further.
const STEP: f32 = 14.0;
const DEEPEST: usize = 3;

/// Nothing for an account without labels.
pub fn labels(
    ui: &Ui,
    look: Look,
    cx: &mut Cx<Ui>,
    layer: &mut Vec<El>,
    account_id: &AccountId,
) -> Option<El> {
    ui.data.labels.of_user(account_id).next()?;
    let is_open = ui.prefs.are_labels_expanded(account_id);
    // Open, each label has its own count. Closed, this one stands for them all and counts a
    // conversation once, however many of the labels it has.
    let unread = if is_open {
        0
    } else {
        ui.data.unread.labeled(account_id)
    };
    let shows_label = matches!(ui.main().nav.place(), MailboxPlace::Label(_));
    let is_current =
        !is_open && shows_label && is_in_scope(ui, Some(account_id)) && !hold_place(ui);
    let pressed = account_id.clone();
    let head = Row::new(format!("labels-{account_id}"), "Labels", Art::Icon(&TAGS))
        .name(with_unread(format!("Labels, {account_id}"), unread))
        .inset(NESTED)
        .current(is_current)
        .expanded(is_open)
        .trailing(unread_badge(look, unread))
        .trailing([chevron(look, is_open)])
        .build(ui, look, layer, move |ui: &mut Ui, _: &mut Tx| {
            let is_open = ui.prefs.are_labels_expanded(&pressed);
            ui.prefs.set_labels_expanded(&pressed, !is_open);
        });
    let key = format!("account-{account_id}-labels");
    let list = panel(look, cx, &key, is_open, |_| {
        label_list(ui, look, layer, account_id)
    });
    Some(
        col()
            .role("listitem")
            .w_full()
            .items_stretch()
            .child(head)
            .child(list),
    )
}

#[expect(clippy::cast_precision_loss, reason = "three at the most")]
fn label_list(ui: &Ui, look: Look, layer: &mut Vec<El>, account_id: &AccountId) -> Vec<El> {
    let order = name_order(ui);
    let items = label_rows::items(&ui.data.labels, std::slice::from_ref(account_id), &order);
    let is_held = hold_place(ui);
    label_rows::rows(&items, &order)
        .into_iter()
        .map(|label_rows::LabelRow { depth, item, name }| {
            let key = format!("label-{account_id}-{}", item.key);
            let unread = ui.data.unread.label(account_id, &item.name);
            let target = Target {
                account_id: Some(account_id.clone()),
                place: MailboxPlace::Label(item.name.clone()),
            };
            let label = FavoriteLabel {
                account_id: account_id.clone(),
                label: item.name,
            };
            let path = &label.label;
            let mut row = Row::new(key.as_str(), name.as_str(), tag(ui, &label))
                .name(with_unread(format!("{path}, {account_id}"), unread))
                .inset(NESTED + STEP * (1 + depth.min(DEEPEST)) as f32)
                .current(!is_held && nav::is_current(ui, &target))
                .trailing(unread_badge(look, unread));
            if name != *path {
                row = row.details(vec![path.clone()]);
            }
            starred_row(ui, look, layer, &key, &label, row, target)
        })
        .collect()
}
