//! The versions that AI has made of a draft, to go back and forth between them.

use super::create;
use super::letter::{Message, Place, letter, letter_mut};
use super::tray::coming_and_going;
use super::versions::{self, Version, VersionId};
use crate::ui::Ui;
use kisa_kit::icons::lucide::X;
use kisa_kit::scroll_fade::{FadeSize, scroll_fade_x};
use kisa_kit::spinner::spinner;
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::button_group::ButtonGroup;
use kisa_kit::ui::toggle::{Toggle, toggle_group};
use kisa_kit::{Look, font};
use rune::{El, Tx, el, row, text};

/// `None` while there is nothing to choose: the form shows the only version, or AI is writing the first
/// and the panel says so.
pub(super) fn strip(ui: &Ui, look: Look, message: Message) -> Option<El> {
    let place = Place::from(message);
    let letter = letter(ui, place)?;
    let versions = &letter.versions;
    let is_told = create::is_asking(ui, message);
    let offered = || {
        let all = versions.all().iter();
        all.filter(move |it| !it.is_blank && !(is_told && it.is_being_created()))
    };
    if offered().count() < 2 && !offered().any(|it| it.is_loading || it.is_waiting) {
        return None;
    }
    let drafts = offered().map(|version| {
        let is_selected = versions.selected() == Some(version.id);
        draft(look, message, version, is_selected, letter.is_locked())
    });
    // The names are those of the styles, which stand right under them in the panel.
    let title = text("Versions")
        .font(font::XS)
        .color(look.theme.muted_foreground)
        .nowrap()
        .a11y_hidden();
    let group = toggle_group("Draft version").mount_whole().children(drafts);
    let strip = row()
        .key(place.key("history"))
        .role("toolbar")
        .label("Draft history")
        .scroll_x()
        .items_center()
        .gap(8.0)
        .pl(16.0)
        .pr(8.0)
        .py(4.0)
        .child(title)
        .child(el().w(1.0).h(12.0).fill(look.theme.border))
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

/// A quiet pill. Only the chosen one can be dismissed, and one that is still to come.
fn draft(
    look: Look,
    message: Message,
    version: &Version,
    is_selected: bool,
    is_disabled: bool,
) -> El {
    let (id, label) = (version.id, version.label());
    let place = Place::from(message);
    let shown = version.progress();
    let is_loading = version.is_loading;
    let can_dismiss = id != VersionId::Original && (is_selected || is_loading);
    let round = Size::Sm.radius();
    let right = if can_dismiss { 0.0 } else { round };
    let ink = if is_selected {
        look.theme.foreground
    } else {
        look.theme.muted_foreground
    };
    let choose = Toggle::new(
        place.key(&format!("draft-{id:?}")),
        format!("Use {label} draft"),
        is_selected,
    )
    .size(Size::Sm)
    .face(move |face| {
        let face = face
            .label(shown)
            .ink(ink)
            .corners([round, right, right, round]);
        if is_loading {
            face.start(spinner(look, 12.0).color(ink))
        } else {
            face
        }
    })
    .disabled(is_disabled || is_loading)
    .on_toggle(move |ui: &mut Ui, tx| versions::select(ui, message, id, tx))
    .build(look);
    let mut group = ButtonGroup::new().child(choose);
    if can_dismiss {
        let (name, help) = if is_loading {
            (format!("Stop waiting for {label} draft"), "Stop".to_owned())
        } else {
            (format!("Dismiss {label} draft"), format!("Dismiss {label}"))
        };
        let dismiss = Button::icon_only(place.key(&format!("dismiss-{id:?}")), name, &X)
            .size(Size::IconSm)
            .icon_size(12.0)
            .variant(if is_selected {
                Variant::Secondary
            } else {
                Variant::Ghost
            })
            .corners([0.0, round, round, 0.0])
            .disabled(is_disabled)
            .on_press(move |ui: &mut Ui, tx: &mut Tx| versions::dismiss(ui, message, id, tx))
            .build(look)
            .help(help);
        group = group.child(dismiss);
    }
    coming_and_going(look, format!("draft-{id:?}"), group.build(look))
}
