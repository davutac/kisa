//! How From, To, Cc and Bcc look, in every form that has them. What they do is `people`'s.

pub(crate) use super::from::from_picker;
use super::letter::{Place, letter, letter_mut};
use super::people::{self, Field, Recipients, recipients_mut};
use crate::hotkeys::{self, Command};
use crate::shell::tip::Tip;
use crate::ui::Ui;
use kisa_contracts::SenderSuggestion;
use kisa_kit::collapse::unfold;
use kisa_kit::icons::{
    self,
    lucide::{ARROW_RIGHT, CIRCLE_ALERT, X},
};
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::combobox::Combobox;
use kisa_kit::ui::input_group::group_button;
use kisa_kit::ui::kbd::kbd;
use kisa_kit::ui::picks::Pick;
use kisa_kit::{Look, font};
use rune::{El, Key, KeyEvent, LiveRegion, Mods, Side, Tx, col, el, row, text};

/// The column of the labels From, To, Cc and Bcc.
pub(super) const LABEL: f32 = 40.0;
const INVALID: &str = "Invalid email address";

/// The three fields. Cc and Bcc show once they are asked for or used.
pub(crate) fn recipients(ui: &Ui, look: Look, place: Place, layer: &mut Vec<El>) -> El {
    let Some(letter) = letter(ui, place) else {
        return el();
    };
    let is_disabled = letter.is_locked();
    let mut fields = col().items_stretch();
    for field in Field::ALL {
        let own = people::recipients(letter, field);
        if field != Field::To && !own.is_visible() {
            fields = fields.child(unfold(look, row_key(place, field), None));
            continue;
        }
        let mut actions = Vec::new();
        if field == Field::To {
            for other in [Field::Cc, Field::Bcc] {
                let is_visible = people::recipients(letter, other).is_visible();
                actions.push(show(ui, look, place, other, is_visible, is_disabled));
            }
        }
        let line = line(ui, look, place, field, own, is_disabled, actions, layer);
        fields = fields.child(if field == Field::To {
            line
        } else {
            unfold(look, row_key(place, field), Some(line))
        });
    }
    fields
}

/// The place Cc or Bcc slides open in.
fn row_key(place: Place, field: Field) -> String {
    format!("{}-row", field.key(place))
}

/// The button that shows Cc or Bcc and goes there, or hides it while it is empty.
fn show(
    ui: &Ui,
    look: Look,
    place: Place,
    field: Field,
    is_visible: bool,
    is_disabled: bool,
) -> El {
    let variant = if is_visible {
        Variant::Secondary
    } else {
        Variant::Ghost
    };
    let button = Button::new(format!("{}-show", field.key(place))).label(field.label());
    let button = group_button(button)
        .variant(variant)
        .ink(look.theme.muted_foreground)
        .disabled(is_disabled)
        .on_press(move |ui: &mut Ui, tx: &mut Tx| people::toggle(ui, place, field, tx))
        .build(look)
        .expanded(is_visible)
        .controls(field.key(place));
    let command = command(place, field);
    hotkeys::help(ui, button, command.label(), command, None)
}

fn command(place: Place, field: Field) -> Command {
    use Command as C;
    match (place, field) {
        (Place::New, Field::To) => C::ComposerFocusTo,
        (Place::New, Field::Cc) => C::ComposerFocusCc,
        (Place::New, Field::Bcc) => C::ComposerFocusBcc,
        (Place::Reply(_), Field::To) => C::ThreadComposerFocusTo,
        (Place::Reply(_), Field::Cc) => C::ThreadComposerFocusCc,
        (Place::Reply(_), Field::Bcc) => C::ThreadComposerFocusBcc,
        (Place::Template, Field::To) => C::TemplatesFocusTo,
        (Place::Template, Field::Cc) => C::TemplatesFocusCc,
        (Place::Template, Field::Bcc) => C::TemplatesFocusBcc,
    }
}

/// A row of a form: 40 high at least, a line under it.
pub(super) fn form_row(look: Look) -> El {
    row()
        .w_full()
        .min_w(0.0)
        .min_h(40.0)
        .items_center()
        .px(16.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], look.theme.border)
        .border_layout()
}

pub(super) fn row_label(look: Look, label: &'static str) -> El {
    text(label)
        .font(font::medium(font::XS_RELAXED))
        .color(look.theme.muted_foreground)
        .w(LABEL)
        .a11y_hidden()
}

#[expect(clippy::too_many_arguments, reason = "one row of the form above")]
fn line(
    ui: &Ui,
    look: Look,
    place: Place,
    field: Field,
    own: &Recipients,
    is_disabled: bool,
    actions: Vec<El>,
    layer: &mut Vec<El>,
) -> El {
    let suggestions = people::suggestions(ui, place, field);
    let hinted = people::hinted(own, &suggestions).filter(|_| !is_disabled);
    let key = field.key(place);
    let on_tab = hinted.clone();
    let combobox = Combobox::new(key.clone(), field.label())
        .values(own.addresses.iter().cloned())
        .suggestions(suggestions.into_iter().map(suggestion))
        .hint(hinted.map(|address| hint(look, address)))
        .error(own.is_invalid.then_some(INVALID))
        .disabled(is_disabled)
        .on_choose(move |ui: &mut Ui, address, tx| people::choose(ui, place, field, address, tx))
        .on_remove(move |ui: &mut Ui, address, tx| people::remove(ui, place, field, address, tx))
        .on_query(move |ui: &mut Ui, _| people::typed(ui, place, field))
        .on_blur(move |ui: &mut Ui, tx| people::commit(ui, place, field, tx))
        .on_key(move |ui: &mut Ui, event, lit, tx| {
            pressed(ui, place, field, event, lit, on_tab.as_deref(), tx)
        })
        .build(
            look,
            &own.typing,
            move |ui: &mut Ui| &mut recipients_mut(letter_mut(ui, place), field).typing,
            layer,
        );

    let mut end = Vec::new();
    if own.is_invalid {
        end.push(invalid(ui, look, layer, &key));
        let clear = Button::icon_only(format!("{key}-clear"), "Clear invalid email address", &X)
            .size(Size::IconXs)
            .ink(look.theme.muted_foreground)
            .on_press(move |ui: &mut Ui, tx: &mut Tx| {
                recipients_mut(letter_mut(ui, place), field).clear();
                people::focus(ui, place, field, tx);
            })
            .build(look)
            .help("Clear");
        end.push(clear);
    }
    end.extend(actions);
    let line = form_row(look)
        .child(row_label(look, field.label()))
        .child(combobox.py(4.0));
    if end.is_empty() {
        line
    } else {
        line.child(row().items_center().gap(2.0).children(end))
    }
}

/// Whether the key is the field's own and not the list's or the text's.
fn pressed(
    ui: &mut Ui,
    place: Place,
    field: Field,
    event: &KeyEvent,
    lit: Option<&str>,
    hinted: Option<&str>,
    tx: &mut Tx,
) -> bool {
    let plain = event.mods == Mods::default();
    match event.key {
        Key::Tab if plain => {
            // Without a suggestion it leaves the field, which takes in what was typed.
            let Some(address) = hinted else {
                return false;
            };
            people::choose(ui, place, field, address, tx);
            true
        }
        // The list takes Enter, unless the text is a whole address that its lit row would replace.
        Key::Enter if lit.is_none() || hinted.is_none() => {
            people::commit(ui, place, field, tx);
            true
        }
        Key::Text(ref typed) if matches!(typed.as_str(), "," | ";" | " ") => {
            people::commit(ui, place, field, tx);
            true
        }
        _ => false,
    }
}

fn suggestion(one: SenderSuggestion) -> Pick<Ui> {
    let (address, name) = (one.address, one.name);
    Pick::new(address.clone(), address.clone()).content(move |look, _| {
        let theme = look.theme;
        let word = |words: &str| {
            text(words.to_owned())
                .font(font::XS_RELAXED)
                .truncate()
                .shrink()
                .min_w(0.0)
        };
        let name = name.as_deref().map(|name| {
            word(name)
                .font(font::medium(font::XS_RELAXED))
                .color(theme.popover_foreground)
        });
        let address = word(&address).color(theme.muted_foreground);
        name.into_iter().chain([address]).collect()
    })
}

/// What Tab would take, behind the typed text. The list names it for assistive technology.
fn hint(look: Look, address: String) -> El {
    let ink = look.theme.muted_foreground;
    row()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .items_center()
        .gap(6.0)
        .inert()
        .a11y_hidden()
        .child(
            row()
                .shrink()
                .min_w(0.0)
                .items_center()
                .gap(6.0)
                .opacity(0.6)
                .child(icons::stroke(&ARROW_RIGHT, 12.0, 2.0).color(ink))
                .child(
                    text(address)
                        .font(font::SM)
                        .color(ink)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                ),
        )
        .child(kbd(look, "Tab"))
}

/// Says why the text is not taken: to the eye on hover or focus, read out at once.
fn invalid(ui: &Ui, look: Look, layer: &mut Vec<El>, field: &str) -> El {
    let key = format!("{field}-error");
    let mark = Button::icon_only(key.clone(), INVALID, &CIRCLE_ALERT)
        .size(Size::IconSm)
        .icon_size(14.0)
        .ink(look.theme.destructive)
        .build(look)
        .role("alert")
        .live_region(LiveRegion::Assertive);
    Tip::new(Side::Top, INVALID).on(ui, look, layer, &key, mark)
}
