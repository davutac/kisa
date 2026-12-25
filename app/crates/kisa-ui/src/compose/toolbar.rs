//! The formatting buttons under a text, and the popover for its links.

use super::letter::{Place, letter, letter_mut};
use super::link;
use crate::ui::Ui;
use kisa_composer::Command as Format;
use kisa_kit::icons::lucide::{
    BOLD, CODE, FILE_CODE, ITALIC, LINK, LIST, LIST_ORDERED, MINUS, QUOTE, REDO_2, STRIKETHROUGH,
    UNDERLINE, UNDO_2,
};
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::input::Input;
use kisa_kit::ui::input_group::{InputGroup, group_button};
use kisa_kit::ui::popover::Popover;
use kisa_kit::ui::toggle::Toggle;
use kisa_kit::ui::toolbar::{toolbar, toolbar_separator};
use kisa_kit::{Look, font};
use rune::{Align, Cx, El, Icon, LiveRegion, Side, Tx, col, el, row, text};

/// Up to this width the buttons are smaller, `39rem`.
const TIGHT: f32 = 624.0;
/// Up to this one they stand in two lines, `22.75rem`.
const TWO_LINES: f32 = 364.0;
/// Up to this width the actions at the end go without their words, or the tools would break apart.
const SHORT: f32 = 580.0;

/// Whether the bar has no room for words beside its icons. From the layout before, as the bar itself.
pub(crate) fn is_short(cx: &mut Cx<Ui>, place: Place) -> bool {
    cx.layout_with(&place.key("tools"), |rect| rect[2] <= SHORT)
        .unwrap_or_default()
}

/// The bar. `actions` stand at its end.
pub(super) fn view(
    ui: &Ui,
    look: Look,
    cx: &mut Cx<Ui>,
    place: Place,
    actions: Vec<El>,
    layer: &mut Vec<El>,
) -> El {
    let Some(letter) = letter(ui, place) else {
        return el();
    };
    let is_disabled = letter.is_locked();
    let key = place.key("tools");
    let (is_tight, has_two_lines) = cx
        .layout_with(&key, |rect| (rect[2] <= TIGHT, rect[2] <= TWO_LINES))
        .unwrap_or_default();
    let marks = letter.body.toolbar();
    let bar = Bar {
        look,
        place,
        is_disabled,
        size: if is_tight { Size::IconSm } else { Size::Icon },
    };
    let separator = if has_two_lines {
        el().w_full().h(0.0)
    } else {
        toolbar_separator(look)
    };
    let items = [
        bar.toggle("Bold", &BOLD, marks.bold, Format::Bold),
        bar.toggle("Italic", &ITALIC, marks.italic, Format::Italic),
        bar.toggle("Underline", &UNDERLINE, marks.underline, Format::Underline),
        bar.toggle(
            "Strikethrough",
            &STRIKETHROUGH,
            marks.strike,
            Format::Strike,
        ),
        bar.toggle("Inline code", &CODE, marks.code, Format::Code),
        bar.link(&letter.link, marks.link, layer),
        separator,
        bar.toggle(
            "Bulleted list",
            &LIST,
            marks.bullet_list,
            Format::BulletList,
        ),
        bar.toggle(
            "Numbered list",
            &LIST_ORDERED,
            marks.numbered_list,
            Format::NumberedList,
        ),
        bar.toggle("Quote", &QUOTE, marks.quote, Format::Quote),
        bar.toggle(
            "Code block",
            &FILE_CODE,
            marks.code_block,
            Format::CodeBlock,
        ),
        bar.button("Horizontal rule", &MINUS, true, |ui, place| {
            letter_mut(ui, place).edit_body(|doc| doc.run(Format::Rule));
        }),
        toolbar_separator(look),
        bar.button("Undo", &UNDO_2, marks.can_undo, |ui, place| {
            letter_mut(ui, place).edit_body(kisa_composer::ComposerDoc::undo);
        }),
        bar.button("Redo", &REDO_2, marks.can_redo, |ui, place| {
            letter_mut(ui, place).edit_body(kisa_composer::ComposerDoc::redo);
        }),
    ];
    let mut format = toolbar("Formatting", items).flex_wrap();
    if is_tight {
        format = format.gap(0.0);
    }
    if has_two_lines {
        format = format.grow(1.0).shrink();
    }
    let tools = row()
        .key(key)
        .w_full()
        .flex_wrap()
        .items_center()
        .gap(2.0)
        .px(8.0)
        .py(4.0)
        .child(format);
    if actions.is_empty() {
        return tools;
    }
    let end = row()
        .justify_end()
        .items_center()
        .gap(4.0)
        .children(actions);
    tools.child(if has_two_lines {
        // The tools need all the room beside it.
        end.self_end()
    } else {
        end.grow(1.0)
    })
}

/// The text changed by a button. The caret goes back to it.
fn changed(ui: &mut Ui, place: Place, tx: &mut Tx) {
    tx.focus(place.body_key(), false);
    if let Place::Reply(win) = place {
        crate::reply::changed(ui, win, tx);
    }
}

struct Bar {
    look: Look,
    place: Place,
    is_disabled: bool,
    size: Size,
}

impl Bar {
    fn key(&self, name: &str) -> String {
        self.place
            .key(&format!("format-{}", name.to_lowercase().replace(' ', "-")))
    }

    fn toggle(
        &self,
        name: &'static str,
        art: &'static Icon,
        is_pressed: bool,
        format: Format,
    ) -> El {
        let place = self.place;
        Toggle::new(self.key(name), name, is_pressed)
            .icon(art)
            .size(self.size)
            .face(|face| face.icon_size(14.0))
            .disabled(self.is_disabled)
            .on_toggle(move |ui: &mut Ui, tx| {
                letter_mut(ui, place).edit_body(|doc| doc.run(format));
                changed(ui, place, tx);
            })
            .build(self.look)
            .help(name)
    }

    fn button(
        &self,
        name: &'static str,
        art: &'static Icon,
        is_enabled: bool,
        run: fn(&mut Ui, Place),
    ) -> El {
        let place = self.place;
        Button::icon_only(self.key(name), name, art)
            .size(self.size)
            .icon_size(14.0)
            .disabled(self.is_disabled || !is_enabled)
            .on_press(move |ui: &mut Ui, tx: &mut Tx| {
                run(ui, place);
                changed(ui, place, tx);
            })
            .build(self.look)
            .help(name)
    }

    /// A popup's button cannot be pressed in as well, so its name says that the caret is in a link,
    /// and the fill shows it.
    fn link(&self, link: &link::LinkEditor, is_active: bool, layer: &mut Vec<El>) -> El {
        let (look, place) = (self.look, self.place);
        let name = if is_active { "Edit link" } else { "Link" };
        let variant = if is_active {
            Variant::Secondary
        } else {
            Variant::Ghost
        };
        let trigger = Button::icon_only(self.key("link"), name, &LINK)
            .variant(variant)
            .size(self.size)
            .icon_size(14.0)
            .disabled(self.is_disabled);

        let input = Input::new(place.key("link-address"), &link.address)
            .name("Link address")
            .placeholder("https://example.com")
            .autofocus()
            .on_edit(move |ui: &mut Ui| &mut letter_mut(ui, place).link.address)
            .on_change(move |ui: &mut Ui, _| letter_mut(ui, place).link.error = None)
            .on_submit(move |ui: &mut Ui, tx| link::apply(ui, place, tx));
        let mut buttons = row().items_center().gap(2.0);
        if is_active {
            let remove = Button::new(place.key("link-remove")).label("Remove");
            buttons = buttons.child(
                group_button(remove)
                    .on_press(move |ui: &mut Ui, tx: &mut Tx| link::remove(ui, place, tx))
                    .build(look),
            );
        }
        let apply = Button::new(place.key("link-apply")).label("Apply");
        buttons = buttons.child(
            group_button(apply)
                .variant(Variant::Secondary)
                .on_press(move |ui: &mut Ui, tx: &mut Tx| link::apply(ui, place, tx))
                .build(look),
        );
        let field = InputGroup::new(input)
            .end_tight(buttons)
            .invalid(link.error.is_some())
            .build(look);
        let error = link.error.map(|error| {
            text(error)
                .font(font::XS_RELAXED)
                .color(look.theme.destructive)
                .px(4.0)
                .live_region(LiveRegion::Assertive)
        });
        let form = col()
            .items_stretch()
            .gap(6.0)
            .on_mount(move |ui: &mut Ui, _| link::opened(letter_mut(ui, place)))
            .child(field)
            .children(error);
        Popover::new(self.key("link-editor"), name)
            .side(Side::Top)
            .align(Align::Start)
            .width(Some(320.0))
            .padding(8.0)
            .child(form)
            .build(
                look,
                trigger,
                link.is_open,
                move |ui: &mut Ui| &mut letter_mut(ui, place).link.is_open,
                layer,
            )
            .help(name)
    }
}
