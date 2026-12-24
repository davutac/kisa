//! Labels the user starred, above the accounts, and the star that puts them there.

use super::row::{Art, GAP, HEIGHT, Row, Trailing, label_color, with_unread};
use super::tip::{self, Tip};
use crate::data::label_rows;
use crate::data::labels::label_key;
use crate::nav::{self, Target};
use crate::prefs::FavoriteLabel;
use crate::ui::Ui;
use kisa_contracts::MailboxPlace;
use kisa_kit::Look;
use kisa_kit::glide::{glide_row, glide_stack};
use kisa_kit::icons::{self, lucide::STAR, lucide::STAR_FILLED, lucide::TAG};
use kisa_kit::island::still;
use kisa_kit::motion::{press_scale, secs};
use kisa_kit::paint::radius;
use kisa_kit::theme::pct;
use rune::{Color, El, Side, Transition, Tx, col, el, memo, row};

/// Between the favorites and what is under them.
pub const AFTER: f32 = 16.0;
/// The room around the rows for their focus rings, which the place cuts off with them.
const RING: f32 = 2.0;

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

fn enter(shown: &mut Option<String>, key: &str, inside: bool, tx: &mut Tx) {
    if inside {
        *shown = Some(key.to_owned());
    } else if shown.as_deref() == Some(key) {
        *shown = None;
    } else {
        tx.live_only();
    }
}

pub fn target(favorite: &FavoriteLabel) -> Target {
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

/// The place of the favorites, as high as they are with the room after them. A new one makes its
/// room, and the others close up behind one that goes. A favorite whose label its account no longer
/// has is left out.
pub fn favorites(ui: &Ui, look: Look, layer: &mut Vec<El>) -> El {
    let shown: Vec<&FavoriteLabel> = ui
        .prefs
        .favorite_labels()
        .filter(|favorite| {
            let account = std::slice::from_ref(&favorite.account_id);
            !label_rows::is_missing(&ui.data.labels, &favorite.label, account)
        })
        .collect();
    let rows: Vec<El> = shown
        .iter()
        .zip(0u16..)
        .map(|(favorite, at)| {
            let (account_id, label) = (&favorite.account_id, &favorite.label);
            let place = label_key(label);
            // The same label starred in two accounts would read alike.
            let is_name_shared = shown
                .iter()
                .any(|other| other.account_id != *account_id && label_key(&other.label) == place);
            let unread = ui.data.unread.label(account_id, label);
            let key = format!("favorite-{account_id}-{place}");
            let to = target(favorite);
            let mut row = Row::new(key.as_str(), label.as_str(), tag(ui, favorite))
                .name(with_unread(format!("{label}, {account_id}"), unread))
                .current(nav::is_current(ui, &to))
                .details(vec![account_id.as_str().to_owned()]);
            if is_name_shared {
                row = row.trailing(Trailing::Account(account_id.as_str().to_owned()));
            }
            let row = row.trailing(Trailing::Unread(unread));
            show_tips(ui, look, layer, &key, favorite, &row);
            // On the sidebar's ground, so that nothing shows through a row that moves over another.
            let item = starred_row(ui, look, &key, favorite, row, to).fill(look.theme.sidebar);
            let top = f32::from(at) * (HEIGHT + GAP);
            glide_row(look, format!("{key}-place"), top, HEIGHT, item)
        })
        .collect();
    let count = f32::from(u16::try_from(rows.len()).unwrap_or(u16::MAX));
    let height = count * (HEIGHT + GAP);
    let mut list = glide_stack("favorites", height);
    if !rows.is_empty() {
        list = list.role("list").label("Favorites");
    }
    let after = if rows.is_empty() { 0.0 } else { AFTER - GAP };
    col()
        .key("favorites-place")
        .items_stretch()
        .mx(-RING)
        .mt(-RING)
        .px(RING)
        .pt(RING)
        .clip_x()
        .clip_y()
        .animated_changes()
        .transition(Transition::none())
        .animated_height(
            RING + height + after,
            look.motion.motion_tween(secs::ROW_GLIDE),
        )
        .child(still(list.children(rows)))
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
///
/// Its tooltips are not in it: see [`show_tips`].
pub fn starred_row(
    ui: &Ui,
    look: Look,
    key: &str,
    label: &FavoriteLabel,
    row: Row,
    to: Target,
) -> El {
    let is_shown = ui.main().shell.stars.is_shown(key);
    let row = row
        .star(is_shown)
        .view(ui, look, move |ui: &mut Ui, tx: &mut Tx| {
            nav::toggle(ui, to.clone(), tx);
        });
    let star = star(ui, look, key, label);
    let (hovered, focused) = (key.to_owned(), key.to_owned());
    el().key(format!("{key}-item"))
        .role("listitem")
        .w_full()
        .hover_group_pointer()
        .on_hover_change(move |ui: &mut Ui, inside, tx: &mut Tx| {
            enter(&mut ui.main_mut().shell.stars.hovered, &hovered, inside, tx);
        })
        .on_focus_within_change(move |ui: &mut Ui, inside, tx: &mut Tx| {
            enter(&mut ui.main_mut().shell.stars.focused, &focused, inside, tx);
        })
        .child(row)
        .child(star)
}

fn star_key(row_key: &str) -> String {
    format!("{row_key}-star")
}

/// The tooltip of a [`starred_row`], or of its star, if either is open.
pub fn show_tips(
    ui: &Ui,
    look: Look,
    layer: &mut Vec<El>,
    key: &str,
    label: &FavoriteLabel,
    row: &Row,
) {
    row.show_tip(ui, look, layer);
    let action = if ui.prefs.is_favorite_label(label) {
        "Remove from Favorites"
    } else {
        "Add to Favorites"
    };
    Tip::new(Side::Right, action).show(ui, look, layer, &star_key(key));
}

fn star(ui: &Ui, look: Look, row_key: &str, label: &FavoriteLabel) -> El {
    let key = star_key(row_key);
    let is_favorite = ui.prefs.is_favorite_label(label);
    memo(
        key.clone(),
        (look.stamp(), is_favorite, &label.label),
        || tip::listen(&key, star_button(look, &key, label, is_favorite)),
    )
}

fn star_button(look: Look, key: &str, label: &FavoriteLabel, is_favorite: bool) -> El {
    let theme = look.theme;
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
        .key(key.to_owned())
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
    rune_headless::Button::new(press_scale(face, look.motion))
        .label(format!("Favorite {}", label.label))
        .pressed(is_favorite)
        .on_press(move |ui: &mut Ui, _: &mut Tx| {
            ui.prefs.toggle_favorite_label(toggled.clone());
        })
        .build()
}
