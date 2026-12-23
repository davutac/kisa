use crate::{Gallery, Page, section};
use kisa_kit::icons::lucide::*;
use kisa_kit::paint::radius;
use kisa_kit::ui::avatar::avatar;
use kisa_kit::ui::breadcrumb::{breadcrumb, crumb};
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::command::{Command, CommandState};
use kisa_kit::ui::item::{Item, ItemSize, ItemVariant};
use kisa_kit::ui::picks::Pick;
use kisa_kit::ui::scroll_area::{BarLook, ScrollBar, scroll_area};
use kisa_kit::ui::settings::{SettingsRow, settings_rows, settings_section};
use kisa_kit::ui::skeleton::skeleton;
use kisa_kit::ui::sortable::{SortableList, SortableState};
use kisa_kit::ui::splitter::{Splitter, SplitterState};
use kisa_kit::ui::switch::Switch;
use kisa_kit::ui::tabs::{Tab, Tabs};
use kisa_kit::ui::toolbar::{toolbar, toolbar_separator};
use kisa_kit::{Look, font};
use rune::{El, ScrollSpec, col, row, text};

pub struct State {
    tab: String,
    bar: ScrollBar,
    sort: SortableState,
    order: Vec<String>,
    splitter: SplitterState,
    width: f32,
    command: CommandState,
}

impl Default for State {
    fn default() -> Self {
        Self {
            tab: "general".to_owned(),
            bar: ScrollBar::default(),
            sort: SortableState::default(),
            order: ["maya@example.com", "jonas@example.com", "team@example.com"]
                .map(str::to_owned)
                .to_vec(),
            splitter: SplitterState::default(),
            width: 180.0,
            command: CommandState::default(),
        }
    }
}

fn say(look: Look, words: &str) -> El {
    text(words.to_owned())
        .font(font::XS_RELAXED)
        .color(look.theme.foreground)
}

fn tabs(look: Look, state: &State) -> El {
    let build = |key: &'static str, vertical: bool| {
        let tabs = Tabs::new(key, "Settings", state.tab.clone())
            .tab(Tab::new("general", "General").icon(&SETTINGS_2))
            .tab(Tab::new("shortcuts", "Shortcuts").icon(&KEYBOARD))
            .tab(if vertical {
                Tab::new("maya", "Maya")
                    .icon(&USER_ROUND)
                    .heading("Accounts")
            } else {
                Tab::new("maya", "Maya").disabled(true)
            });
        let tabs = if vertical { tabs.vertical() } else { tabs };
        tabs.build(
            look,
            say(look, "The chosen tab's panel"),
            |g: &mut Gallery, id: &str, _| id.clone_into(&mut g.lists.tab),
        )
    };
    let (across, panel) = build("tabs-across", false);
    let (down, side) = build("tabs-down", true);
    row()
        .gap(32.0)
        .items_start()
        .child(col().gap(8.0).child(across).child(panel))
        .child(row().gap(16.0).child(down.w(207.0)).child(side))
}

fn scrolling(look: Look, state: &State) -> El {
    let lines = (1..40).map(|at| {
        say(
            look,
            &format!("Line {at} of a list that is longer than its box"),
        )
    });
    let scroller = col()
        .key("lines")
        .scroll(ScrollSpec::default())
        .h(120.0)
        .child(col().padding(12.0).gap(4.0).children(lines));
    let area = scroll_area(look, "lines", &state.bar, BarLook::Overlay, scroller)
        .w(280.0)
        .h(120.0)
        .radius(radius::LG)
        .border(1.0, look.theme.border);
    let bones = col()
        .gap(8.0)
        .child(skeleton(look, radius::MD).w(160.0).h(16.0))
        .child(skeleton(look, radius::MD).w(220.0).h(16.0));
    row().gap(32.0).items_start().child(area).child(bones)
}

fn sorting(look: Look, state: &State) -> El {
    let mut list = SortableList::new("accounts", "Accounts").gap(4.0);
    for mail in &state.order {
        let name = mail.clone();
        list = list.row(mail.clone(), mail.clone(), move |handle| {
            let grip = Button::icon_only("grip", format!("Move {name}"), &GRIP_VERTICAL)
                .variant(Variant::Ghost)
                .size(Size::IconXs)
                .build(look);
            row()
                .w(260.0)
                .h(36.0)
                .px(8.0)
                .gap(8.0)
                .items_center()
                .radius(radius::MD)
                .fill(look.theme.muted)
                .child(handle.wire(grip))
                .child(avatar(look, &name[..1].to_uppercase(), 24.0))
                .child(say(look, &name))
        });
    }
    let list = list.build(
        look,
        &state.sort,
        |g: &mut Gallery| &mut g.lists.sort,
        |g: &mut Gallery, order, _| g.lists.order = order,
    );
    let pane = |width: Option<f32>, words: &str| {
        let pane = row()
            .h(120.0)
            .center()
            .fill(look.theme.muted)
            .child(say(look, words));
        match width {
            Some(width) => pane.w(width),
            None => pane.grow(1.0),
        }
    };
    let split = row()
        .w(360.0)
        .h(120.0)
        .child(
            row()
                .child(pane(Some(state.width), &format!("{:.0}", state.width)))
                .child(
                    Splitter::new("split", "Resize sidebar", state.width, 180.0)
                        .range(120.0, 260.0)
                        .on_change(|g: &mut Gallery, width, _| g.lists.width = width)
                        .build(look, &state.splitter, |g: &mut Gallery| {
                            &mut g.lists.splitter
                        }),
                ),
        )
        .child(pane(None, "rest"));
    row().gap(32.0).items_start().child(list).child(split)
}

fn rows(look: Look) -> El {
    settings_section(
        look,
        "Reading",
        None,
        settings_rows(
            look,
            [
                SettingsRow::new(look, "Mark as read on open")
                    .description(look, "A thread counts as read once you open it.")
                    .action(Switch::new("read", "Mark as read on open", true).build(look))
                    .build(look),
                SettingsRow::new(look, "Found by a search")
                    .highlighted(true)
                    .action(
                        Button::new("reset")
                            .label("Reset")
                            .variant(Variant::Outline)
                            .build(look),
                    )
                    .build(look),
            ],
        ),
    )
}

fn small(look: Look) -> El {
    let button = |key: &'static str, name: &'static str, art| {
        Button::icon_only(key, name, art)
            .variant(Variant::Ghost)
            .build(look)
    };
    let bar = toolbar(
        "Format",
        [
            button("bold", "Bold", &BOLD),
            button("italic", "Italic", &ITALIC),
            toolbar_separator(look),
            button("list", "List", &LIST),
        ],
    );
    let way = breadcrumb(
        look,
        [crumb(look, "Maya", false), crumb(look, "Inbox", true)],
    );
    let items = col()
        .items_stretch()
        .gap(16.0)
        .children([
            Item::new("offer.pdf")
                .description("184 KB")
                .icon(&FILE_TEXT)
                .variant(ItemVariant::Outline)
                .action(
                    Button::icon_only("remove", "Remove", &X)
                        .variant(Variant::Ghost)
                        .size(Size::IconSm)
                        .build(look),
                )
                .build(look),
            Item::new("Nothing attached")
                .size(ItemSize::Xs)
                .variant(ItemVariant::Muted)
                .build(look),
        ])
        .w(300.0);
    row()
        .gap(32.0)
        .items_start()
        .child(col().gap(12.0).child(bar).child(way))
        .child(items)
}

fn commands(look: Look, state: &State) -> El {
    let pick = |id: &'static str, art, keys: &'static str| {
        Pick::new(id, id)
            .icon(art, 16.0)
            .content(move |look, _| {
                vec![
                    say(look, id).font(font::SM).grow(1.0),
                    kisa_kit::ui::kbd::kbd(look, keys),
                ]
            })
            .shape(|row| row.h(36.0).px(12.0).gap(12.0))
    };
    Command::new("palette", "Commands")
        .placeholder("Search mail")
        .group(
            "Commands",
            [
                pick("Archive", &ARCHIVE, "E"),
                pick("New email", &SQUARE_PEN, "N"),
            ],
        )
        .autofocus(false)
        .build(look, &state.command, |g: &mut Gallery| &mut g.lists.command)
        .w(420.0)
}

pub fn page(gallery: &Gallery, look: Look) -> Page {
    let state = &gallery.lists;
    Page::plain(
        col()
            .gap(28.0)
            .child(section(look, "Tabs", tabs(look, state)))
            .child(section(
                look,
                "Scroll area and skeleton",
                scrolling(look, state),
            ))
            .child(section(look, "Sortable and splitter", sorting(look, state)))
            .child(section(look, "Settings", rows(look)))
            .child(section(look, "Toolbar, breadcrumb, items", small(look)))
            .child(section(look, "Command", commands(look, state))),
    )
}
