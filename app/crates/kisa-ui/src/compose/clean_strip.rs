//! The versions a clean-up has made of a draft, to go back and forth between them.

use super::clean::{self, Version, VersionId};
use super::letter::{Message, Place, letter, letter_mut};
use super::tray::coming_and_going;
use crate::ui::Ui;
use kisa_kit::Look;
use kisa_kit::icons::lucide::X;
use kisa_kit::scroll_fade::{FadeSize, scroll_fade_x};
use kisa_kit::spinner::spinner;
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::button_group::ButtonGroup;
use kisa_kit::ui::toggle::{Toggle, toggle_group};
use rune::{El, Tx, row};

/// `None` until a clean-up was asked for: the original alone is no history.
pub(super) fn strip(ui: &Ui, look: Look, message: Message) -> Option<El> {
    let place = Place::from(message);
    let letter = letter(ui, place)?;
    let clean = &letter.clean;
    let is_history = |version: &Version| version.id != VersionId::Original;
    if !clean.versions().iter().any(is_history) {
        return None;
    }
    let versions = clean.versions().iter().map(|version| {
        let is_selected = clean.selected() == Some(version.id);
        draft(look, message, version, is_selected, letter.is_locked())
    });
    let group = toggle_group("Draft version")
        .mount_whole()
        .children(versions);
    let strip = row()
        .key(place.key("history"))
        .role("toolbar")
        .label("Draft history")
        .scroll_x()
        .px(8.0)
        .py(4.0)
        .child(group);
    let edges = [FadeSize::Auto; 2];
    Some(scroll_fade_x(
        look,
        strip,
        letter.history_fades,
        edges,
        move |ui: &mut Ui| &mut letter_mut(ui, place).history_fades,
    ))
}

fn draft(
    look: Look,
    message: Message,
    version: &Version,
    is_selected: bool,
    is_disabled: bool,
) -> El {
    let (id, label) = (version.id, version.label());
    let place = Place::from(message);
    let shown = if version.is_loading {
        label.replace("Clean", "Cleaning…")
    } else {
        label.clone()
    };
    let is_original = id == VersionId::Original;
    let corners = if is_original {
        [Size::Sm.radius(); 4]
    } else {
        [Size::Sm.radius(), 0.0, 0.0, Size::Sm.radius()]
    };
    let ink = look.theme.foreground;
    let is_loading = version.is_loading;
    let choose = Toggle::new(
        place.key(&format!("draft-{id:?}")),
        format!("Use {label} draft"),
        is_selected,
    )
    .size(Size::Sm)
    .variant(Variant::Outline)
    .face(move |face| {
        let face = face.label(shown).corners(corners);
        if is_loading {
            face.start(spinner(look, 12.0).color(ink))
        } else {
            face
        }
    })
    .disabled(is_disabled || is_loading)
    .on_toggle(move |ui: &mut Ui, _| clean::select(ui, message, id))
    .build(look);
    let mut group = ButtonGroup::new().child(choose);
    if !is_original {
        let variant = if is_selected {
            Variant::Default
        } else {
            Variant::Outline
        };
        let dismiss = Button::icon_only(
            place.key(&format!("dismiss-{id:?}")),
            format!("Dismiss {label} draft"),
            &X,
        )
        .size(Size::IconSm)
        .variant(variant)
        .corners([0.0, Size::IconSm.radius(), Size::IconSm.radius(), 0.0])
        .disabled(is_disabled)
        .on_press(move |ui: &mut Ui, _: &mut Tx| clean::dismiss(ui, message, id))
        .build(look)
        .help(format!("Dismiss {label}"));
        group = group.child(dismiss);
    }
    coming_and_going(look, format!("draft-{id:?}"), group.build(look))
}
