use crate::{Gallery, Page, section};
use kisa_kit::icons::lucide::*;
use kisa_kit::spinner::spinner;
use kisa_kit::ui::alert::Alert;
use kisa_kit::ui::badge::{BadgeVariant, badge, count};
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::button_group::ButtonGroup;
use kisa_kit::ui::checkbox::Checkbox;
use kisa_kit::ui::empty::Empty;
use kisa_kit::ui::field::Field;
use kisa_kit::ui::input::{Input, SecretField};
use kisa_kit::ui::input_group::{InputGroup, group_button};
use kisa_kit::ui::kbd::{kbd, kbd_group, kbd_in_field};
use kisa_kit::ui::progress::{ProgressBar, progress_ring};
use kisa_kit::ui::radio::{Radio, radio_group};
use kisa_kit::ui::separator::separator;
use kisa_kit::ui::switch::Switch;
use kisa_kit::ui::toggle::{Toggle, toggle_group};
use kisa_kit::{Look, font};
use rune::{El, SecretInput, TextEdit, col, row, text};

pub struct State {
    checked: bool,
    on: bool,
    starred: bool,
    choice: usize,
    name: TextEdit,
    empty: TextEdit,
    note: TextEdit,
    secret: SecretInput,
    progress: f32,
}

impl Default for State {
    fn default() -> Self {
        Self {
            checked: true,
            on: true,
            starred: true,
            choice: 0,
            name: TextEdit::new("Maya Lindqvist"),
            empty: TextEdit::new(""),
            note: TextEdit::new("Two lines of a note\nthat grows as it is typed"),
            secret: SecretInput::empty(),
            progress: 0.4,
        }
    }
}

fn line(children: impl IntoIterator<Item = El>) -> El {
    row().gap(8.0).items_center().flex_wrap().children(children)
}

fn buttons(look: Look) -> El {
    let variants = [
        (Variant::Default, "Default"),
        (Variant::Outline, "Outline"),
        (Variant::Secondary, "Secondary"),
        (Variant::Ghost, "Ghost"),
        (Variant::Destructive, "Destructive"),
        (Variant::Ai, "Ask AI"),
        (Variant::Link, "Link"),
    ];
    let plain = variants
        .map(|(variant, label)| Button::new(label).label(label).variant(variant).build(look));
    let disabled = variants.map(|(variant, label)| {
        Button::new(format!("{label}-off"))
            .label(label)
            .variant(variant)
            .disabled(true)
            .build(look)
    });
    let sizes = [Size::Xs, Size::Sm, Size::Default, Size::Lg]
        .iter()
        .enumerate()
        .map(|(at, size)| {
            Button::new(format!("size-{at}"))
                .label("Archive")
                .icon(&ARCHIVE)
                .variant(Variant::Outline)
                .size(*size)
                .build(look)
        });
    let icons = [Size::IconXs, Size::IconSm, Size::Icon, Size::IconLg]
        .iter()
        .enumerate()
        .map(|(at, size)| {
            Button::icon_only(format!("icon-{at}"), "Reply", &REPLY)
                .size(*size)
                .build(look)
                .help("Reply")
        });
    col()
        .gap(12.0)
        .child(line(plain))
        .child(line(disabled))
        .child(line(sizes.chain(icons)))
        .child(line([
            ButtonGroup::new()
                .name("Send")
                .button(Button::new("send").label("Send").icon(&SEND))
                .separator()
                .button(
                    Button::new("later")
                        .name("Send later")
                        .icon(&CHEVRON_DOWN)
                        .size(Size::Icon),
                )
                .build(look),
            ButtonGroup::new()
                .button(Button::new("one").label("Plain").variant(Variant::Outline))
                .button(Button::new("two").label("Rich").variant(Variant::Outline))
                .text("Format")
                .build(look),
            Button::new("busy")
                .label("Saving")
                .start(spinner(look, 14.0).color(look.theme.primary_foreground))
                .disabled(true)
                .build(look),
            Button::new("open")
                .label("Opened")
                .variant(Variant::Ghost)
                .end_icon(&CHEVRON_DOWN)
                .popup(rune::HasPopup::Menu, true)
                .build(look),
        ]))
}

fn choices(state: &State, look: Look) -> El {
    let toggles = toggle_group("Formatting").children([
        Toggle::new("star", "Star", state.starred)
            .icon(&STAR)
            .on_toggle(|g: &mut Gallery, _| g.controls.starred = !g.controls.starred)
            .build(look),
        Toggle::new("bold", "Bold", !state.starred)
            .icon(&BOLD)
            .build(look),
        Toggle::new("outline", "List", state.starred)
            .icon(&LIST)
            .variant(Variant::Outline)
            .build(look),
        Toggle::new("off", "Quote", true)
            .icon(&QUOTE)
            .disabled(true)
            .build(look),
    ]);
    let radios = radio_group("Reply with").children(["Codex", "Claude"].iter().enumerate().map(
        |(at, name)| {
            row()
                .gap(8.0)
                .items_center()
                .child(
                    Radio::new(*name, *name, state.choice == at)
                        .on_select(move |g: &mut Gallery, _| g.controls.choice = at)
                        .build(look),
                )
                .child(text(*name).font(font::XS_RELAXED))
        },
    ));
    row()
        .gap(24.0)
        .items_center()
        .child(
            Checkbox::new("check", "Remember", state.checked)
                .on_toggle(|g: &mut Gallery, _| g.controls.checked = !g.controls.checked)
                .build(look),
        )
        .child(Checkbox::new("check-off", "Off", false).build(look))
        .child(
            Checkbox::new("check-mixed", "Some", false)
                .mixed(true)
                .build(look),
        )
        .child(
            Checkbox::new("check-dim", "Off", true)
                .disabled(true)
                .build(look),
        )
        .child(
            Switch::new("switch", "Notifications", state.on)
                .on_toggle(|g: &mut Gallery, _| g.controls.on = !g.controls.on)
                .build(look),
        )
        .child(Switch::new("switch-off", "Off", false).build(look))
        .child(
            Switch::new("switch-dim", "Off", true)
                .disabled(true)
                .build(look),
        )
        .child(radios)
        .child(toggles)
}

fn fields(state: &State, look: Look) -> El {
    let theme = look.theme;
    col()
        .w(360.0)
        .gap(16.0)
        .child(
            Field::new(
                Input::new("name", &state.name)
                    .name("Name")
                    .on_edit(|g: &mut Gallery| &mut g.controls.name)
                    .build(look),
            )
            .label("Name")
            .description("Shown beside your address in mail you send.")
            .build(look),
        )
        .child(
            Field::new(
                Input::new("empty", &state.empty)
                    .placeholder("name@example.com")
                    .invalid(true)
                    .on_edit(|g: &mut Gallery| &mut g.controls.empty)
                    .build(look),
            )
            .label("Email")
            .error(Some("Enter an email address."))
            .build(look),
        )
        .child(
            Input::new("note", &state.note)
                .name("Note")
                .area()
                .on_edit(|g: &mut Gallery| &mut g.controls.note)
                .build(look),
        )
        .child(
            SecretField::new("secret", "App password", &state.secret)
                .placeholder("App password")
                .on_edit(|g: &mut Gallery| &mut g.controls.secret)
                .build(look),
        )
        .child(
            InputGroup::new(
                Input::new("search", &state.empty)
                    .placeholder("Search")
                    .on_edit(|g: &mut Gallery| &mut g.controls.empty),
            )
            .start_icon(look, &SEARCH)
            .end_tight(kbd_in_field(look, "/"))
            .build(look),
        )
        .child(
            InputGroup::new(
                Input::new("search-2", &state.name)
                    .name("Search people")
                    .on_edit(|g: &mut Gallery| &mut g.controls.name),
            )
            .start_icon(look, &SEARCH)
            .end_tight(group_button(Button::new("clear").name("Clear").icon(&X)).build(look))
            .build(look),
        )
        .child(
            Input::new("dim", &state.name)
                .name("Dim")
                .disabled(true)
                .build(look),
        )
        .child(separator(look))
        .child(
            row()
                .gap(12.0)
                .items_center()
                .child(ProgressBar::new("Indexing", Some(state.progress), 160.0).build(look))
                .child(ProgressBar::new("Working", None, 80.0).build(look))
                .child(progress_ring(
                    look,
                    "Indexing",
                    Some(state.progress),
                    16.0,
                    theme.foreground,
                ))
                .child(progress_ring(look, "Working", None, 16.0, theme.primary))
                .child(
                    Button::new("more-progress")
                        .label("More")
                        .size(Size::Xs)
                        .variant(Variant::Outline)
                        .on_press(|g: &mut Gallery| {
                            g.controls.progress = (g.controls.progress + 0.25) % 1.0;
                        })
                        .build(look),
                ),
        )
}

fn small(look: Look) -> El {
    line([
        badge(look, BadgeVariant::Default, None, "Default"),
        badge(look, BadgeVariant::Secondary, None, "Secondary"),
        badge(look, BadgeVariant::Outline, Some(&CHECK), "Connected"),
        badge(look, BadgeVariant::Destructive, None, "Failed"),
        badge(look, BadgeVariant::Ghost, None, "Ghost"),
        count(look, "3"),
        count(look, "128"),
        kbd(look, "E"),
        kbd_group(look, ["⌘", "Enter"]),
    ])
}

pub fn page(gallery: &Gallery, look: Look) -> Page {
    let state = &gallery.controls;
    let alerts = col()
        .w(420.0)
        .gap(12.0)
        .child(
            Alert::new("Sign in again")
                .icon(&TRIANGLE_ALERT)
                .destructive()
                .description("The server refused the password for this account.")
                .action(
                    Button::new("sign-in")
                        .label("Sign in")
                        .size(Size::Xs)
                        .variant(Variant::Outline)
                        .build(look),
                )
                .build(look),
        )
        .child(
            Alert::new("Indexing is paused")
                .icon(&INFO)
                .description("Search finds only what is already on this computer.")
                .build(look),
        );
    let empty = Empty::new("Nothing here yet")
        .icon(&INBOX)
        .description("Mail that you archive stays searchable.")
        .child(
            Button::new("refresh")
                .label("Refresh")
                .variant(Variant::Outline)
                .build(look),
        )
        .build(look);
    Page::plain(
        col()
            .gap(28.0)
            .child(section(look, "Buttons", buttons(look)))
            .child(section(look, "Choices", choices(state, look)))
            .child(section(look, "Badges and keys", small(look)))
            .child(
                row()
                    .gap(32.0)
                    .items_start()
                    .child(section(look, "Fields", fields(state, look)))
                    .child(section(
                        look,
                        "Notices",
                        col().gap(24.0).child(alerts).child(empty),
                    )),
            ),
    )
}
