use crate::{Gallery, Page, section};
use kisa_kit::icons::lucide::*;
use kisa_kit::ui::button::{Button, Variant};
use kisa_kit::ui::color_picker::{ColorState, color_panel, swatch};
use kisa_kit::ui::combobox::{Combobox, ComboboxState};
use kisa_kit::ui::command::{Command, CommandState};
use kisa_kit::ui::date_picker::{DatePicker, DateState, DateValue};
use kisa_kit::ui::input::{Input, put_text};
use kisa_kit::ui::kbd::kbd;
use kisa_kit::ui::menu::{Entry, Menu, MenuItem, MenuState, MenuWidth, value_button};
use kisa_kit::ui::picks::{Highlight, Pick};
use kisa_kit::ui::popover::{Popover, popover_description, popover_title};
use kisa_kit::ui::select::{Select, SelectState};
use kisa_kit::ui::time_input::{HourCycle, TimeInput, TimeState, TimeValue};
use kisa_kit::ui::trigger_menu::TriggerMenu;
use kisa_kit::{Look, font};
use rune::{Align, El, TextEdit, col, icon, row, text};

const TODAY: DateValue = match DateValue::new(2026, 12, 22) {
    Some(day) => day,
    None => unreachable!(),
};

pub struct State {
    pub menu: MenuState,
    density: &'static str,
    labels: [bool; 3],
    pub select: SelectState,
    font: String,
    pub stash: bool,
    pub about: bool,
    command: CommandState,
    chosen: String,
    pub people: ComboboxState,
    to: Vec<String>,
    draft: TextEdit,
    pub slash: bool,
    highlight: Highlight,
    pub date: DateState,
    time: TimeState,
    color: ColorState,
    pub pick_color: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            menu: MenuState::default(),
            density: "comfortable",
            labels: [true, false, false],
            select: SelectState::default(),
            font: "geist".to_owned(),
            stash: false,
            about: false,
            command: CommandState::default(),
            chosen: String::new(),
            people: ComboboxState::default(),
            to: vec![
                "maya@example.com".to_owned(),
                "jonas@example.com".to_owned(),
            ],
            draft: TextEdit::new("/me"),
            slash: false,
            highlight: Highlight::default(),
            date: DateState::new(Some(TODAY), Some("de-DE")),
            time: TimeState::new(TimeValue::hm(9, 30)),
            color: ColorState::new("#7c5cff"),
            pick_color: false,
        }
    }
}

fn line(children: impl IntoIterator<Item = El>) -> El {
    row().gap(12.0).items_start().flex_wrap().children(children)
}

fn menus(look: Look, state: &State, layer: &mut Vec<El>) -> El {
    let dot = |color| swatch(look, color).w(8.0).h(8.0).radius(4.0);
    let colors = [0xe5_48_4d, 0x30_a4_6c, 0x7c_5c_ff].map(rune::Color::srgb);
    let names = ["Work", "Travel", "Receipts"];
    let labels = (0..3).map(|at| {
        MenuItem::check(names[at], names[at], state.labels[at])
            .start(dot(colors[at]))
            .closes(false)
            .on_select(move |g: &mut Gallery, _| {
                g.popups.labels[at] = !g.popups.labels[at];
            })
    });
    let sizes = ["comfortable", "compact"].map(|size| {
        Entry::from(
            MenuItem::radio(size, size, state.density == size)
                .on_select(move |g: &mut Gallery, _| g.popups.density = size),
        )
    });
    let menu = Menu::new("labels")
        .label("Labels")
        .width(MenuWidth::Points(224.0))
        .group("Labels", labels)
        .separator()
        .item(MenuItem::submenu("density", "Density", sizes))
        .item(
            MenuItem::new("archive", "Archive")
                .icon(&ARCHIVE)
                .end(kbd(look, "E")),
        )
        .item(MenuItem::new("off", "Not now").icon(&MOON).disabled(true))
        .separator()
        .item(MenuItem::new("new", "New label").icon(&PLUS))
        .build(
            look,
            Button::icon_only("labels", "Labels", &TAG).variant(Variant::Ghost),
            &state.menu,
            |g: &mut Gallery| &mut g.popups.menu,
            layer,
        );
    let select = Select::new("font", "Font")
        .option("system", "System")
        .option("geist", "Geist")
        .option("serif", "Serif")
        .option("mono", "Monospace")
        .current(Some(state.font.clone()))
        .width(160.0)
        .build(
            look,
            &state.select,
            |g: &mut Gallery| &mut g.popups.select,
            |g: &mut Gallery, id: &str, _| g.popups.font = id.to_owned(),
            layer,
        );
    line([
        menu,
        select,
        value_button(look, "Order", "Newest first").build(look),
    ])
}

fn popovers(look: Look, state: &State, layer: &mut Vec<El>) -> El {
    let theme = look.theme;
    let pick = |id: &'static str, title: &'static str| {
        Pick::new(id, title)
            .content(move |look, _| {
                vec![
                    col()
                        .items_stretch()
                        .grow(1.0)
                        .min_w(0.0)
                        .child(
                            text(title)
                                .font(font::XS_RELAXED)
                                .color(look.theme.popover_foreground)
                                .truncate(),
                        )
                        .child(
                            text("Saved 2 hours ago")
                                .font(font::XS_RELAXED)
                                .color(look.theme.muted_foreground),
                        ),
                ]
            })
            .on_choose(move |g: &mut Gallery, _| {
                title.clone_into(&mut g.popups.chosen);
                g.popups.stash = false;
            })
    };
    let command = Command::new("stash", "Stashed drafts")
        .placeholder("Search stashed drafts")
        .empty("No stashed drafts")
        .group(
            "Drafts",
            [
                pick("a", "Notes for Thursday"),
                pick("b", "Offer for the flat"),
                pick("c", "Re: Invoice 1042"),
            ],
        )
        .autofocus(true)
        .build(look, &state.command, |g: &mut Gallery| {
            &mut g.popups.command
        });
    let stash = Popover::new("stash-popover", "Stashed drafts")
        .width(Some(320.0))
        .padding(0.0)
        .align(Align::Start)
        .child(command)
        .build(
            look,
            Button::new("stash")
                .label("Stashed drafts")
                .icon(&FILES)
                .variant(Variant::Outline),
            state.stash,
            |g: &mut Gallery| &mut g.popups.stash,
            layer,
        );
    let about = Popover::new("about", "About labels")
        .align(Align::Center)
        .child(popover_title(look, "About labels"))
        .child(popover_description(
            look,
            "A label belongs to one account. It stays on a thread until you take it off.",
        ))
        .child(
            Button::new("got-it")
                .label("Got it")
                .on_press(|g: &mut Gallery| g.popups.about = false)
                .build(look),
        )
        .build(
            look,
            Button::new("about")
                .label("About")
                .variant(Variant::Secondary),
            state.about,
            |g: &mut Gallery| &mut g.popups.about,
            layer,
        );
    let color = Popover::new("color", "Pick color")
        .width(Some(256.0))
        .align(Align::Start)
        .gap(8.0)
        .child(color_panel(
            look,
            "label-color",
            &state.color,
            |g: &mut Gallery| &mut g.popups.color,
            |_: &mut Gallery, _, _| {},
        ))
        .build(
            look,
            Button::new("color")
                .name("Pick color")
                .variant(Variant::Outline)
                .child(swatch(look, state.color.color()))
                .child(
                    text(state.color.hex())
                        .font(font::XS_RELAXED.mono())
                        .color(theme.foreground),
                )
                .end(icon(&CHEVRON_DOWN, 14.0).color(theme.muted_foreground)),
            state.pick_color,
            |g: &mut Gallery| &mut g.popups.pick_color,
            layer,
        );
    line([stash, about, color])
}

fn people(look: Look, state: &State, layer: &mut Vec<El>) -> El {
    let suggestions = ["lena@example.com", "leo@example.com", "lea@example.com"]
        .map(|mail| Pick::new(mail, mail));
    Combobox::new("to", "To")
        .values(state.to.iter().cloned())
        .suggestions(suggestions)
        .placeholder("Add people")
        .on_choose(|g: &mut Gallery, id: &str, _| {
            g.popups.to.push(id.to_owned());
            g.popups.people.clear();
        })
        .on_remove(|g: &mut Gallery, id: &str, _| g.popups.to.retain(|to| to != id))
        .on_query(|g: &mut Gallery, _| g.popups.people.open())
        .build(
            look,
            &state.people,
            |g: &mut Gallery| &mut g.popups.people,
            layer,
        )
}

fn slash(look: Look, state: &State, layer: &mut Vec<El>) -> El {
    let menu = TriggerMenu::new("slash", "Templates").picks(
        ["Meeting notes", "Message received", "Merci"].map(|name| {
            Pick::new(name, name).on_choose(move |g: &mut Gallery, _| {
                put_text(&mut g.popups.draft, name);
                g.popups.slash = false;
            })
        }),
    );
    let keys = menu.on_key(
        |g: &mut Gallery| &mut g.popups.highlight,
        |g: &mut Gallery, _| g.popups.slash = false,
    );
    let field = Input::new("slash-field", &state.draft)
        .name("Message")
        .on_edit(|g: &mut Gallery| &mut g.popups.draft)
        .on_change(|g: &mut Gallery, _| {
            g.popups.slash = g.popups.draft.text.starts_with('/');
        })
        .on_key(
            move |g: &mut Gallery, event: &rune::KeyEvent, tx: &mut rune::Tx| {
                g.popups.slash && keys(g, event, tx)
            },
        )
        .build(look);
    if state.slash {
        menu.build(
            look,
            &state.highlight,
            |g: &mut Gallery| &mut g.popups.highlight,
            [37.0, 456.0, 1.0, 20.0],
            layer,
        );
    }
    field
}

fn dates(look: Look, state: &State, layer: &mut Vec<El>) -> El {
    let today = TODAY;
    let date = DatePicker::new("date", "Date", today)
        .min(today)
        .locale(Some("de-DE"))
        .focus_next(TimeInput::<Gallery>::first_segment("time"))
        .build(
            look,
            &state.date,
            |g: &mut Gallery| &mut g.popups.date,
            layer,
        );
    let time = |key: &'static str, cycle| {
        TimeInput::new(key, "Time", cycle)
            .build(look, &state.time, |g: &mut Gallery| &mut g.popups.time)
    };
    line([
        row().w(228.0).child(date),
        row().w(112.0).child(time("time", HourCycle::H24)),
        row().w(112.0).child(time("time-12", HourCycle::H12)),
    ])
}

pub fn page(gallery: &Gallery, look: Look) -> Page {
    let state = &gallery.popups;
    let mut overlays = Vec::new();
    let content = col()
        .gap(28.0)
        .child(section(
            look,
            "Menus and select",
            menus(look, state, &mut overlays),
        ))
        .child(section(
            look,
            "Popovers",
            popovers(look, state, &mut overlays),
        ))
        .child(section(
            look,
            "Date and time",
            dates(look, state, &mut overlays),
        ))
        .child(section(
            look,
            "Combobox",
            people(look, state, &mut overlays),
        ))
        .child(section(
            look,
            "Menu at the caret",
            slash(look, state, &mut overlays),
        ));
    Page { content, overlays }
}
