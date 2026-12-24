//! The list as it is drawn. Search results are the same list with other words around it.

use super::placeholder::{Placeholder, Trailing};
use super::row::{self, Shared};
use super::scroll::{self, LIST};
use super::{bar, labels, list, placeholder, row_key, selection};
use crate::nav;
use crate::ui::Ui;
use kisa_contracts::{Mailbox, MailboxPlace};
use kisa_kit::Look;
use kisa_kit::glide::glide_stack;
use kisa_kit::island::ease_in;
use kisa_kit::ui::scroll_area::{BarLook, scroll_area};
use rune::{Cx, El, Key, Mods, ScrollSpec, Tx, col, el};
use std::collections::HashSet;

/// The room under the last row, and with the selection's bar over it.
const BELOW: f32 = 16.0;
pub(super) const BELOW_BAR: f32 = 80.0;

const EDGE: Option<f32> = Some(0.0);
/// How the words of an emptied list come: from this far below, in this many seconds.
const RISE: f32 = 4.0;
const EMPTIED: f32 = 0.2;

/// What stands around the rows.
pub(crate) struct Shows {
    pub name: String,
    /// The label every row would carry.
    pub omitted: Option<String>,
    pub placeholder: Placeholder,
    pub trailing: Trailing,
}

/// The mailbox under the title bar.
pub fn view(ui: &Ui, look: Look, _cx: &mut Cx<Ui>, layer: &mut Vec<El>) -> El {
    let place = ui.main().nav.place();
    let name = match place {
        MailboxPlace::System(Mailbox::Inbox) => "Inbox",
        MailboxPlace::System(Mailbox::Sent) => "Sent",
        MailboxPlace::System(Mailbox::Spam) => "Spam",
        MailboxPlace::System(Mailbox::Starred) => "Starred",
        MailboxPlace::System(Mailbox::Trash) => "Trash",
        MailboxPlace::Label(name) => name,
    };
    let shows = Shows {
        name: name.to_owned(),
        omitted: Some(labels::of_place(place).to_owned()),
        placeholder: placeholder::of_mailbox(ui),
        trailing: placeholder::after_mailbox(ui),
    };
    list_view(ui, look, layer, shows)
}

/// How much room the list keeps under its last row now.
pub(super) fn room_below(ui: &Ui) -> f32 {
    if ui.main().mailbox.checked.is_empty() {
        BELOW
    } else {
        BELOW_BAR
    }
}

pub(crate) fn list_view(ui: &Ui, look: Look, layer: &mut Vec<El>, shows: Shows) -> El {
    let region = col()
        .key("mailbox")
        .role("region")
        .label(shows.name)
        .w_full()
        .grow(1.0)
        .min_h(0.0);
    let state = &ui.main().mailbox;
    let is_empty = state.list.is_empty();
    if is_empty && !state.is_emptied {
        return region.child(shows.placeholder.view(ui, look));
    }
    // After the last row the list stays, so that the row can leave. What stands there now comes in
    // over it.
    let instead = is_empty.then(|| {
        let shell = el().key("emptied").pin(EDGE, EDGE, EDGE, EDGE);
        let words = shows.placeholder.view(ui, look);
        ease_in(look, shell, (0.0, RISE), EMPTIED, words)
    });
    let trailing = if is_empty {
        Trailing::None
    } else {
        shows.trailing
    };

    let shared = Shared {
        omitted: shows.omitted.as_deref(),
        shows_account: nav::scope(ui).len() > 1,
        clock: ui.clock.stamp(),
    };
    let content = col()
        .w_full()
        .pb(room_below(ui))
        .child(rows(ui, look, &shared))
        .children(trailing.view(ui, look));
    let [top, bottom] = scroll::fades(&state.scroll, &state.list);
    let mut scroller = col()
        .key(LIST)
        .w_full()
        .scroll(ScrollSpec::default())
        .role("grid")
        .label("Conversations")
        .row_count(state.list.rows().len())
        .focusable(true)
        .no_focus_ring()
        .on_scroll_offset_state(scroll::moved)
        .on_mount(scroll::came)
        .on_unmount(scroll::left)
        .on_focus_change(focused)
        .on_key(|ui: &mut Ui, event, tx| match event.key {
            Key::Left | Key::Right if event.mods == Mods::default() => {
                row::walk(ui, event.key == Key::Right, tx)
            }
            _ => false,
        })
        .child(content);
    if !look.motion.off() {
        scroller = scroller.clip_fade_linear(0.0, top, 0.0, bottom);
    }
    if let Some(key) = &state.selected
        && state.list.position(key).is_some()
    {
        scroller = scroller.active_descendant(row_key(key));
    }
    let area = scroll_area(look, LIST, &state.scroll.bar, BarLook::Overlay, scroller);
    region
        .child(area.w_full().grow(1.0))
        .children(instead)
        .children(pinned(ui, look))
        .children(bar::view(ui, look, layer))
}

fn rows(ui: &Ui, look: Look, shared: &Shared<'_>) -> El {
    let state = &ui.main().mailbox;
    let (list, scroll) = (&state.list, &state.scroll);
    let viewport = if scroll.viewport > 0.0 {
        scroll.viewport
    } else {
        look.window.1
    };
    let drawn = list.drawn(scroll.offset, viewport);
    // A drag belongs to the row it started on, which has to stay while the list scrolls under it.
    let held = state
        .painting
        .as_ref()
        .and_then(|painting| list.position(painting.anchor()))
        .filter(|at| !drawn.contains(at));
    let shown: Vec<usize> = drawn.chain(held).collect();
    let ids: HashSet<String> = shown
        .iter()
        .map(|at| row_key(&list.rows()[*at].key))
        .collect();
    state.rooms.keep(|id| ids.contains(id));
    state.dots.keep(|id| ids.contains(id));
    let rows = shown
        .into_iter()
        .map(|at| row::view(ui, look, &list.rows()[at], at, shared));
    glide_stack(format!("rows-{}", state.generation), list.height()).children(rows)
}

/// The heading of the day at the top, over the rows of that day as they scroll under it.
fn pinned(ui: &Ui, look: Look) -> Option<El> {
    let state = &ui.main().mailbox;
    let (at, pushed) = list::pinned(&state.list, state.scroll.offset)?;
    let latest_at = state.list.rows()[at].thread.latest_at;
    Some(
        el().key("pinned-day")
            .pin(Some(0.0), Some(-1.0), Some(0.0), None)
            .offset(0.0, pushed)
            .inert()
            .child(row::day(ui, look, latest_at)),
    )
}

/// The keyboard came to the list by Tab: it needs a row to stand on.
fn focused(ui: &mut Ui, is_inside: bool, tx: &mut Tx) {
    let state = &ui.main().mailbox;
    let has_row = state
        .selected
        .as_ref()
        .is_some_and(|key| state.list.position(key).is_some());
    if !is_inside || has_row || !tx.focus_visible() || !state.checked.is_empty() {
        tx.live_only();
        return;
    }
    let at = state.list.first_below(state.scroll.offset);
    if let Some(key) = state.list.rows().get(at).map(|row| row.key.clone()) {
        selection::set_current(ui, key);
    }
}

/// What stands at the end of the title bar over the list. The breadcrumb says it all, and an open
/// conversation puts its own actions there.
pub fn titlebar(_ui: &Ui, _look: Look, _cx: &mut Cx<Ui>, _layer: &mut Vec<El>) -> El {
    el()
}
