//! Labels the user starred, above the accounts, and the star that puts them there.

use super::row::{Art, Row, label_color, unread_badge, with_unread};
use super::tip::Tip;
use crate::data::label_rows;
use crate::data::labels::label_key;
use crate::nav::{self, Target};
use crate::prefs::FavoriteLabel;
use crate::ui::Ui;
use kisa_contracts::MailboxPlace;
use kisa_kit::icons::{self, lucide::STAR, lucide::STAR_FILLED, lucide::TAG};
use kisa_kit::motion::{press_scale, secs};
use kisa_kit::paint::radius;
use kisa_kit::theme::pct;
use kisa_kit::{Look, font};
use rune::{Color, El, Side, Tx, col, el, row, text};

/// The row whose star shows, by its key.
#[derive(Default)]
pub struct Stars {
    hovered: Option<String>,
    focused: Option<String>,
}

impl Stars {
    fn is_shown(&self, key: &str) -> bool {
        [&self.hovered, &self.focused]
            .into_iter()
            .any(|shown| shown.as_deref() == Some(key))
    }
}

fn enter(shown: &mut Option<String>, key: &str, inside: bool) {
    if inside {
        *shown = Some(key.to_owned());
    } else if shown.as_deref() == Some(key) {
        *shown = None;
    }
}

fn target(favorite: &FavoriteLabel) -> Target {
    Target {
        account_id: Some(favorite.account_id.clone()),
        place: MailboxPlace::Label(favorite.label.clone()),
    }
}

/// Whether a favorite shows the place on screen. The rows below the accounts then do not, so that
/// only one row reads as current.
pub fn hold_place(ui: &Ui) -> bool {
    ui.prefs
        .favorite_labels()
        .any(|favorite| nav::is_current(ui, &target(favorite)))
}

/// Nothing until there is one. A favorite whose label its account no longer has is left out.
pub fn favorites(ui: &Ui, look: Look, layer: &mut Vec<El>) -> Option<El> {
    let shown: Vec<&FavoriteLabel> = ui
        .prefs
        .favorite_labels()
        .filter(|favorite| {
            let account = std::slice::from_ref(&favorite.account_id);
            !label_rows::is_missing(&ui.data.labels, &favorite.label, account)
        })
        .collect();
    if shown.is_empty() {
        return None;
    }

    let rows: Vec<El> = shown
        .iter()
        .map(|favorite| {
            let (account_id, label) = (&favorite.account_id, &favorite.label);
            let place = label_key(label);
            // The same label starred in two accounts would read alike.
            let is_name_shared = shown
                .iter()
                .any(|other| other.account_id != *account_id && label_key(&other.label) == place);
            let account = is_name_shared.then(|| {
                text(account_id.as_str().to_owned())
                    .font(font::sized(11.0, font::leading::NORMAL))
                    .color(look.theme.muted_foreground)
                    .truncate()
                    .max_w(80.0)
            });
            let unread = ui.data.unread.label(account_id, label);
            let key = format!("favorite-{account_id}-{place}");
            let to = target(favorite);
            let row = Row::new(key.as_str(), label.as_str(), tag(ui, favorite))
                .name(with_unread(format!("{label}, {account_id}"), unread))
                .current(nav::is_current(ui, &to))
                .details(vec![account_id.as_str().to_owned()])
                .trailing(account)
                .trailing(unread_badge(look, unread));
            starred_row(ui, look, layer, &key, favorite, row, to)
        })
        .collect();
    Some(
        col()
            .key("favorites")
            .role("list")
            .label("Favorites")
            .items_stretch()
            .gap(2.0)
            .children(rows),
    )
}

/// The icon of a label's row, in the label's colour.
pub fn tag(ui: &Ui, label: &FavoriteLabel) -> Art {
    match label_color(ui.data.labels.color(&label.account_id, &label.label)) {
        Some(color) => Art::Coloured(&TAG, color),
        None => Art::Icon(&TAG),
    }
}

/// A row that opens a label, with a star at its end that puts the label among the favorites or takes
/// it out. The star shows while the pointer is over the row or the keyboard is on either.
pub fn starred_row(
    ui: &Ui,
    look: Look,
    layer: &mut Vec<El>,
    key: &str,
    label: &FavoriteLabel,
    row: Row,
    to: Target,
) -> El {
    let is_shown = ui.main().shell.stars.is_shown(key);
    let row = row
        .star(is_shown)
        .build(ui, look, layer, move |ui: &mut Ui, tx: &mut Tx| {
            nav::toggle(ui, to.clone(), tx);
        });
    let star = star(ui, look, layer, key, label);
    let (hovered, focused) = (key.to_owned(), key.to_owned());
    el().key(format!("{key}-item"))
        .role("listitem")
        .w_full()
        .hover_group_pointer()
        .on_hover_change(move |ui: &mut Ui, inside, _| {
            enter(&mut ui.main_mut().shell.stars.hovered, &hovered, inside);
        })
        .on_focus_within_change(move |ui: &mut Ui, inside, _| {
            enter(&mut ui.main_mut().shell.stars.focused, &focused, inside);
        })
        .child(row)
        .child(star)
}

fn star(ui: &Ui, look: Look, layer: &mut Vec<El>, row_key: &str, label: &FavoriteLabel) -> El {
    let theme = look.theme;
    let key = format!("{row_key}-star");
    let is_favorite = ui.prefs.is_favorite_label(label);
    let curve = look.motion.css_transition(secs::DEFAULT);
    let art = if is_favorite {
        icons::stroke(&STAR_FILLED, 12.0, 2.0).color(theme.mail_star)
    } else {
        icons::stroke(&STAR, 12.0, 2.0)
            .color(theme.muted_foreground)
            .group_color(theme.foreground)
            .group_motion(curve, curve)
    };
    let face = row()
        .key(key.clone())
        .size(24.0, 24.0)
        .items_center()
        .justify_center()
        .radius(radius::MD)
        .fill(Color::TRANSPARENT)
        .hover_fill(theme.pick(theme.muted, pct(theme.muted, 0.5)))
        .hover_group_pointer()
        .hover_motion(curve, curve)
        .pin(None, Some(4.0), Some(6.0), None)
        .group_opacity(0.0, 1.0)
        .group_motion(curve, curve)
        .child(art);
    let toggled = label.clone();
    let button = rune_headless::Button::new(press_scale(face, look.motion))
        .label(format!("Favorite {}", label.label))
        .pressed(is_favorite)
        .on_press(move |ui: &mut Ui, _: &mut Tx| {
            ui.prefs.toggle_favorite_label(toggled.clone());
        })
        .build();
    let action = if is_favorite {
        "Remove from Favorites"
    } else {
        "Add to Favorites"
    };
    Tip::new(Side::Right, action).on(ui, look, layer, &key, button)
}
