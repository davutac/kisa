//! The column beside the page: the search, and the tabs or what the search found.

use super::search::{self, Item};
use super::{Page, choose, go_to_found, page, state};
use crate::hotkeys::{self, Command};
use crate::shell;
use crate::ui::Ui;
use kisa_contracts::AccountProvider;
use kisa_kit::icons::lucide::{DATABASE, KEYBOARD, PLUS, SETTINGS_2, SPARKLES};
use kisa_kit::island::still;
use kisa_kit::paint::radius;
use kisa_kit::theme::pct;
use kisa_kit::ui::button::{Button, Variant};
use kisa_kit::ui::command::{self, CommandParts, command_field};
use kisa_kit::ui::kbd::kbd;
use kisa_kit::ui::picks::Pick;
use kisa_kit::{Look, font, icons};
use rune::{El, Icon, Orientation, ScrollSpec, Tx, col, el, row, text};
use rune_headless::{TabItem, Tabs};

pub(super) const SEARCH: &str = "settings-search";
const TABS: &str = "settings-tabs";
const WIDTH: f32 = 224.0;
/// 16 above, a line of 16, 4 below, and the gap to the first tab.
const HEADING: f32 = 38.0;

/// The key of a page's tab.
pub(super) fn tab_key(page: &Page) -> String {
    format!("{TABS}-{}", page.id())
}

/// The column, and the page as the panel of its tab.
pub(super) fn nav(ui: &Ui, look: Look, content: El) -> (El, El) {
    let theme = look.theme;
    let view = &ui.main().settings.view;
    let is_searching = !view.search.query.text.trim().is_empty();
    let (tabs, panel) = tabs(ui, look, content);
    let CommandParts { input, list } = results(ui, look);

    let mut field = command_field(look, input);
    if !is_searching && let Some(key) = hotkeys::hint(ui, Command::SettingsFocusSearch).first() {
        field = field.child(kbd(look, key.clone()).a11y_hidden());
    }
    let mut column = col()
        .items_stretch()
        .w(WIDTH)
        .min_h(0.0)
        .fill(theme.sidebar)
        .pt(12.0)
        .pl(8.0)
        .pr(9.0)
        .pb(8.0)
        .child(
            el().pin(None, Some(0.0), Some(0.0), Some(0.0))
                .w(1.0)
                .fill(theme.border)
                .inert(),
        )
        .child(field);
    if is_searching {
        // The list brings 4 points around its rows, which here stand flush with the field.
        column = column.gap(8.0).child(list.mx(-4.0).mt(-4.0).grow(1.0));
    } else {
        column = column.gap(8.0).child(
            col()
                .key("settings-tabs-column")
                .items_stretch()
                .gap(4.0)
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(tabs)
                .child(still(
                    Button::new("settings-add-account")
                        .label("Add account")
                        .variant(Variant::Ghost)
                        .icon(&PLUS)
                        .ink(theme.muted_foreground)
                        .font(font::sized(13.0, font::leading::SM))
                        .height(32.0)
                        .px(8.0)
                        .gap(10.0)
                        .on_press(|ui: &mut Ui, tx: &mut Tx| shell::add_account(ui, tx))
                        .build(look)
                        .justify_start(),
                )),
        );
    }
    (column, panel)
}

fn tabs(ui: &Ui, look: Look, content: El) -> (El, El) {
    let current = page(ui).clone();
    let mut pages: Vec<(Page, El)> = [
        (Page::General, &SETTINGS_2),
        (Page::Shortcuts, &KEYBOARD),
        (Page::AiWriting, &SPARKLES),
        (Page::Data, &DATABASE),
    ]
    .into_iter()
    .map(|(page, art): (Page, &'static Icon)| {
        let ink = tab_ink(look, page == current);
        (page, ink(icons::stroke(art, 16.0, 2.0)))
    })
    .collect();
    for account in ui.data.accounts.all() {
        let page = Page::Account(account.account_id.clone());
        let ink = tab_ink(look, page == current);
        let icon = shell::provider_icon(look, account.provider, look.theme.muted_foreground);
        // A provider's logo has its own colours.
        let icon = match account.provider {
            AccountProvider::Imap => ink(icon),
            _ => icon,
        };
        pages.push((page, icon));
    }

    let selected = pages
        .iter()
        .position(|(page, _)| *page == current)
        .unwrap_or(0);
    let mut content = Some(content);
    let mut tabs = Tabs::new(TABS)
        .label("Sections")
        .orientation(Orientation::Vertical)
        .selected(selected)
        .tablist(col().items_stretch().gap(2.0))
        .on_select_tx(|ui: &mut Ui, _, id: &str, tx: &mut Tx| {
            if let Some(page) = Page::from_id(ui, id) {
                choose(ui, page, tx);
            }
        });
    let mut has_heading = false;
    for (page, icon) in pages {
        let is_account = matches!(page, Page::Account(_));
        let heads = is_account && !std::mem::replace(&mut has_heading, is_account);
        let is_selected = page == current;
        let mut item = TabItem::new(page.id(), page.label())
            .trigger(tab(look, &page, icon, is_selected, heads).key(tab_key(&page)));
        if is_selected && let Some(content) = content.take() {
            item = item.panel(content);
        }
        tabs = tabs.tab(item);
    }
    let (strip, panel) = tabs.build_parts();
    (strip, panel.unwrap_or_else(col))
}

fn tab_ink(look: Look, is_selected: bool) -> impl Fn(El) -> El {
    let theme = look.theme;
    move |el| {
        if is_selected {
            el.color(theme.foreground)
        } else {
            el.color(theme.muted_foreground)
                .group_color(theme.foreground)
        }
    }
}

/// As `kisa_kit::ui::tabs` draws one. That has no place for a provider's logo.
fn tab(look: Look, page: &Page, icon: El, is_selected: bool, heads: bool) -> El {
    let theme = look.theme;
    let mut face = row()
        .h(32.0)
        .min_w(0.0)
        .px(8.0)
        .gap(10.0)
        .items_center()
        .radius(radius::MD)
        .focus_ring(2.0, -2.0, theme.ring)
        .hover_group_pointer();
    if is_selected {
        face = face.fill(theme.pick(theme.sidebar_accent, theme.muted));
        if theme.dark {
            face = face.hover_fill(pct(theme.muted, 0.5));
        }
    } else {
        face = face.hover_fill(pct(theme.muted, theme.pick(1.0, 0.5)));
    }
    if heads {
        // For the eye alone, as a tab list holds only tabs.
        face = face.mt(HEADING).child(
            text("Accounts")
                .font(font::medium(font::XS))
                .color(theme.muted_foreground)
                .absolute(8.0, 16.0 - HEADING)
                .inert()
                .a11y_hidden(),
        );
    }
    if matches!(page, Page::Account(_)) {
        face = face.help(page.label().to_owned());
    }
    let style = font::sized(13.0, font::leading::SM);
    let style = if is_selected {
        font::medium(style)
    } else {
        style
    };
    still(
        face.child(icon.a11y_hidden()).child(
            tab_ink(look, is_selected)(text(page.label().to_owned()).font(style))
                .truncate()
                .shrink()
                .min_w(0.0)
                .a11y_hidden(),
        ),
    )
}

fn results(ui: &Ui, look: Look) -> CommandParts {
    let search = &ui.main().settings.view.search;
    let found = search::find(ui, &search.query.text);
    command::Command::new(SEARCH, "Search settings")
        .placeholder("Search")
        .empty("No settings match")
        .font(font::sized(13.0, font::leading::SM))
        .max_height(None)
        .autofocus(false)
        .picks(found.into_iter().map(pick))
        .parts(look, search, |ui: &mut Ui| &mut state(ui).view.search)
}

fn pick(item: Item) -> Pick<Ui> {
    let id = item.id();
    let Item {
        page,
        setting,
        group,
        title,
        ..
    } = item;
    let is_stacked = group.is_some();
    let place = setting.map(|_| match group {
        Some(group) => format!("{} · {group}", page.label()),
        None => page.label().to_owned(),
    });
    let name = match &place {
        Some(place) => format!("{title} {place}"),
        None => title.clone(),
    };
    Pick::new(id, name)
        .content(move |look, _| {
            let title = text(title.clone())
                .font(font::sized(13.0, font::leading::SM))
                .truncate()
                .shrink()
                .min_w(0.0);
            let place = place.clone().map(|place| {
                text(place)
                    .font(font::XS)
                    .color(look.theme.muted_foreground)
                    .truncate()
                    .shrink()
                    .min_w(0.0)
            });
            let mut content = vec![title];
            if is_stacked {
                content.extend(place);
                return vec![
                    col()
                        .items_stretch()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .children(content),
                ];
            }
            content.extend(place);
            // Both give way in proportion to their length.
            vec![
                row()
                    .items_center()
                    .justify_between()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(8.0)
                    .children(content),
            ]
        })
        .shape(|row| row.min_h(32.0))
        .on_choose(move |ui: &mut Ui, tx: &mut Tx| go_to_found(ui, &page, setting, tx))
}
