//! An account's labels, behind one row that starts closed, so that a long list never pushes the
//! accounts below it out of reach.

use super::accounts::is_in_scope;
use super::favorites::{hold_place, show_tips, starred_row, tag, target};
use super::row::{Art, GAP, HEIGHT, NESTED, Row, Trailing, panel, with_unread};
use crate::data::label_rows::LabelRow;
use crate::nav;
use crate::prefs::FavoriteLabel;
use crate::ui::Ui;
use kisa_contracts::{AccountId, MailboxPlace};
use kisa_kit::Look;
use kisa_kit::icons::lucide::TAGS;
use rune::{Cx, El, GrowthSpec, Tx, col, el};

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
        .trailing(Trailing::Unread(unread))
        .trailing(Trailing::Chevron(is_open))
        .build(ui, look, layer, move |ui: &mut Ui, _: &mut Tx| {
            let is_open = ui.prefs.are_labels_expanded(&pressed);
            ui.prefs.set_labels_expanded(&pressed, !is_open);
        });
    let key = format!("account-{account_id}-labels");
    let list = panel(look, cx, &key, is_open, |_| {
        vec![label_list(ui, look, layer, account_id)]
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

/// Builds only the rows around what the sidebar shows of them: an account may have hundreds of
/// labels, and each would cost something in every frame.
fn label_list(ui: &Ui, look: Look, layer: &mut Vec<El>, account_id: &AccountId) -> El {
    let rows = ui.data.labels.rows(account_id);
    if let Some(open) = ui.main().shell.tips.open()
        && let Some(open) = open.strip_prefix(&row_key(account_id, ""))
    {
        for row in rows.iter().filter(|row| open.starts_with(&row.item.key)) {
            let (key, label, row) = label_row(ui, account_id, row);
            show_tips(ui, look, layer, &key, &label, &row);
        }
    }
    let (keyed, built) = (account_id.clone(), account_id.clone());
    col()
        .key(format!("labels-{account_id}-rows"))
        .w_full()
        .items_stretch()
        .gap(GAP)
        .growth(GrowthSpec::default())
        .virtual_rows(
            rows.len(),
            HEIGHT,
            move |ui: &Ui, at| match ui.data.labels.rows(&keyed).get(at) {
                Some(row) => row.item.key.as_str().into(),
                None => "".into(),
            },
            move |ui: &Ui, at| {
                let Some(row) = ui.data.labels.rows(&built).get(at) else {
                    return el();
                };
                let (key, label, row) = label_row(ui, &built, row);
                let target = target(&label);
                starred_row(ui, look, &key, &label, row, target)
            },
        )
}

fn row_key(account_id: &AccountId, label: &str) -> String {
    format!("label-{account_id}-{label}")
}

#[expect(clippy::cast_precision_loss, reason = "three at the most")]
fn label_row(ui: &Ui, account_id: &AccountId, row: &LabelRow) -> (String, FavoriteLabel, Row) {
    let LabelRow { depth, item, name } = row;
    let key = row_key(account_id, &item.key);
    let unread = ui.data.unread.label(account_id, &item.name);
    let label = FavoriteLabel {
        account_id: account_id.clone(),
        label: item.name.clone(),
    };
    let path = &label.label;
    let is_current = nav::is_current(ui, &target(&label)) && !hold_place(ui);
    let mut row = Row::new(key.as_str(), name.as_str(), tag(ui, &label))
        .name(with_unread(format!("{path}, {account_id}"), unread))
        .inset(NESTED + STEP * (1 + (*depth).min(DEEPEST)) as f32)
        .current(is_current)
        .trailing(Trailing::Unread(unread));
    if name != path {
        row = row.details(vec![path.clone()]);
    }
    (key, label, row)
}
