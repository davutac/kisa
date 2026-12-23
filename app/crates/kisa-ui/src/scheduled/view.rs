//! The page: the rows, or what stands in their place, and what is said over them.

use super::scroll::{self, LIST};
use super::{actions, is_editing, row, selection};
use crate::compose;
use crate::hotkeys::{self, Command};
use crate::shell::page_titlebar;
use crate::ui::Ui;
use kisa_kit::glide::glide_stack;
use kisa_kit::icons::lucide::CALENDAR_CLOCK;
use kisa_kit::paint::{radius, shadow, shadows};
use kisa_kit::spinner::spinner;
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::empty::Empty;
use kisa_kit::ui::scroll_area::{BarLook, scroll_area};
use kisa_kit::{Look, font};
use rune::{Cx, El, LiveRegion, ScrollSpec, Span, Tx, col, el, rich, row as line, text};
use std::collections::HashSet;

/// The page: the list, or `compose::view` while one of its emails is open.
pub fn view(ui: &Ui, look: Look, cx: &mut Cx<Ui>, layer: &mut Vec<El>) -> El {
    if is_editing(ui) {
        return compose::view(ui, look, cx, layer);
    }
    let state = &ui.main().scheduled;
    let mut page = col()
        .role("region")
        .label("Scheduled")
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .items_stretch()
        .child(list(ui, look));
    if state.list.is_empty() {
        page = page.child(placeholder(look, state.feed.is_loading()));
    }
    if let Some(error) = state.feed.failure() {
        page = page.child(failure(ui, look, error));
    }
    page
}

fn list(ui: &Ui, look: Look) -> El {
    let state = &ui.main().scheduled;
    let rows = state.list.rows();
    let rows = &rows[state.list.drawn(state.scroll.offset, state.scroll.viewport)];
    let ids: HashSet<String> = rows.iter().map(|at| row::row_key(&at.item.key)).collect();
    state.rooms.keep(|id| ids.contains(id));
    let stack = glide_stack(
        format!("scheduled-rows-{}", state.generation),
        state.list.height(),
    )
    .children(rows.iter().map(|at| row::view(ui, look, at)));
    let mut scroller = col()
        .key(LIST)
        .scroll(ScrollSpec::default())
        .role("grid")
        .label("Scheduled emails")
        .focusable(true)
        .items_stretch()
        .pb(16.0)
        .child(stack)
        .on_scroll_offset_state(scroll::moved)
        .on_mount(scroll::came)
        .on_unmount(scroll::left)
        .on_key(selection::walk);
    if let Some(item) = selection::current(ui) {
        scroller = scroller.active_descendant(format!("{}-open", row::row_key(&item.key)));
    }
    if state.feed.has_more() && state.feed.failure().is_none() {
        scroller = scroller.child(
            line().w_full().py(16.0).justify_center().child(
                text("Loading more…")
                    .font(font::SM)
                    .color(look.theme.muted_foreground)
                    .live_region(LiveRegion::Polite),
            ),
        );
    }
    if !look.motion.off() {
        let [top, bottom] = state.scroll.fades();
        scroller = scroller.clip_fade_linear(0.0, top, 0.0, bottom);
    }
    scroll_area(look, LIST, &state.scroll.bar, BarLook::Overlay, scroller).grow(1.0)
}

fn placeholder(look: Look, is_loading: bool) -> El {
    let empty = if is_loading {
        Empty::new("Loading scheduled emails…")
            .media(spinner(look, 16.0).color(look.theme.foreground))
    } else {
        Empty::new("No scheduled emails")
            .description("Choose Schedule send from a new email.")
            .icon(&CALENDAR_CLOCK)
    };
    col()
        .pin(Some(16.0), Some(16.0), Some(16.0), Some(16.0))
        .center()
        .live_region(LiveRegion::Polite)
        .child(empty.build(look))
}

fn failure(ui: &Ui, look: Look, error: &str) -> El {
    let theme = look.theme;
    let retry = Button::new("scheduled-retry")
        .label("Try again")
        .variant(Variant::Secondary)
        .size(Size::Xs)
        .disabled(ui.main().scheduled.feed.is_loading())
        .on_press(|ui: &mut Ui, _: &mut Tx| actions::try_again(ui))
        .build(look);
    let retry = hotkeys::help(ui, retry, "Try again", Command::ScheduledReload, None);
    let bar = line()
        .items_center()
        .justify_center()
        .gap(8.0)
        .px(12.0)
        .py(8.0)
        .radius(radius::MD)
        .fill(theme.popover)
        .child(
            text(error.to_owned())
                .font(font::XS)
                .color(theme.destructive)
                .live_region(LiveRegion::Polite)
                .shrink(),
        )
        .child(retry);
    el().pin(Some(16.0), None, Some(16.0), Some(16.0))
        .child(shadows(bar.w_full(), shadow::SM))
}

/// "Scheduled", and the account if one is chosen.
pub fn titlebar(ui: &Ui, look: Look, _cx: &mut Cx<Ui>, _layer: &mut Vec<El>) -> El {
    let Some(account_id) = ui.main().nav.account() else {
        return page_titlebar(look, "Scheduled", Vec::new());
    };
    let theme = look.theme;
    let name = "Scheduled";
    let words = format!("{name} · {account_id}");
    let quiet = Span::new(name.len(), words.len())
        .weight(400.0)
        .color(theme.muted_foreground);
    let title = rich(words, vec![quiet])
        .font(font::medium(font::SM))
        .color(theme.foreground)
        .truncate()
        .shrink()
        .min_w(0.0)
        .role("heading");
    line()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .items_center()
        .pl(16.0)
        .child(title)
}
