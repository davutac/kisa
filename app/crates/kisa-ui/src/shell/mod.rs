//! The main window around its page: titlebar, sidebar and footer.
//!
//! The page itself comes from the module it belongs to, through [`content`] and [`titlebar`].

mod accounts;
mod breadcrumb;
mod buttons;
mod conversation_window;
mod favorites;
mod footer;
mod index_button;
mod labels;
mod row;
#[cfg(feature = "scenes")]
pub(crate) mod scenes;
mod search_row;
mod sidebar;
mod style_notice;
pub mod tip;
mod titlebar;
mod update_button;

pub use accounts::provider_icon;
pub use breadcrumb::back_label;
pub use conversation_window::conversation_window;
pub use search_row::SEARCH_BUTTON;
pub(crate) use style_notice::{learn_styles, offer_styles, stop_learning, styles_seen};
pub use titlebar::{SLOT as TITLEBAR_SLOT, page_titlebar, title_actions};

use crate::hotkeys::Command;
use crate::nav::{self, Page};
use crate::ui::Ui;
use crate::windows::MAIN;
use crate::{compose, mailbox, reader, scheduled, search, templates};
use buttons::{HIDE_SIDEBAR, SHOW_SIDEBAR};
use kisa_kit::Look;
use kisa_kit::scroll_fade::EdgeFades;
use kisa_kit::ui::scroll_area::ScrollBar;
use kisa_kit::ui::sortable::SortableState;
use kisa_kit::ui::splitter::SplitterState;
use rune::{Cx, El, Key, KeyEvent, Tx, col, row};
use std::time::Duration;

#[derive(Default)]
pub struct State {
    tips: tip::Tips,
    splitter: SplitterState,
    /// The sidebar's width while its edge is dragged. It is saved when the edge is let go.
    width: Option<f32>,
    /// The sidebar's width last changed by showing or hiding it, which eases, and not by its edge.
    is_easing: bool,
    sorting: SortableState,
    stars: favorites::Stars,
    nav_fades: EdgeFades,
    nav_bar: ScrollBar,
    update_ring: update_button::Ring,
    style_notice: style_notice::Notice,
    /// What the Search button says while the list shows results.
    query: String,
}

/// Hears every key before anything else and spends none: Escape closes a tooltip and still does what
/// else it does. Rune draws nothing for a key nobody spent, hence the detour.
pub(crate) fn key_pressed(ui: &Ui, event: &KeyEvent, tx: &mut Tx) {
    if event.key == Key::Escape && ui.main().shell.tips.is_open() {
        ui.after(MAIN, Duration::ZERO, |ui, _| {
            ui.main_mut().shell.tips.close()
        });
        tx.request_poll();
    }
}

/// Opens Add account, or brings it forward.
pub fn add_account(ui: &Ui, _tx: &mut Tx) {
    ui.ask(
        MAIN,
        |service, done| service.open_account_setup(done),
        |ui, reply, tx| {
            if let Err(error) = reply {
                ui.show_error(MAIN, error.message(), tx);
            }
        },
    );
}

/// Shows or hides the sidebar, as its button does. Hiding it ends a search, whose results would be
/// left without a name or a way to clear them.
pub fn toggle_sidebar(ui: &mut Ui, tx: &mut Tx) {
    let was_open = ui.prefs.sidebar_open();
    if was_open && search::shows_results(ui) {
        search::exit(ui, tx);
    }
    show_sidebar(ui, !was_open);

    // A hidden sidebar must not keep the keyboard, nor a toggle that is gone: it goes to the toggle
    // now on screen. Anywhere else, such as in a field, it stays.
    let is_stranded = tx.focused().is_none_or(|key| key == SHOW_SIDEBAR)
        || (was_open && tx.focus_within(sidebar::SIDEBAR));
    if is_stranded {
        let toggle = if was_open { SHOW_SIDEBAR } else { HIDE_SIDEBAR };
        tx.focus_when_shown(toggle, tx.by_keys());
    }
}

fn show_sidebar(ui: &mut Ui, is_open: bool) {
    ui.main_mut().shell.is_easing = true;
    ui.prefs.set_sidebar_open(is_open);
}

/// Shows the sidebar and leaves the keyboard where it is.
pub fn reveal_sidebar(ui: &mut Ui) {
    if !ui.prefs.sidebar_open() {
        show_sidebar(ui, true);
    }
}

/// Names the search whose results the list shows, for the sidebar's Search button. The search module
/// calls it whenever it shows results.
pub fn name_search(ui: &mut Ui, query: impl Into<String>) {
    ui.main_mut().shell.query = query.into();
}

/// The page on screen, for the content column.
pub fn content(ui: &Ui, look: Look, cx: &mut Cx<Ui>, layer: &mut Vec<El>) -> El {
    match nav::page(ui) {
        Page::Mailbox if ui.main().reader.is_some() => reader::view(ui, MAIN, look, cx, layer),
        Page::Mailbox if search::shows_results(ui) => search::results(ui, look, cx, layer),
        Page::Mailbox => mailbox::view(ui, look, cx, layer),
        Page::Compose => compose::view(ui, look, cx, layer),
        Page::Scheduled => scheduled::view(ui, look, cx, layer),
        Page::Templates => templates::view(ui, look, cx, layer),
    }
}

/// What the page puts in the middle of the titlebar. Over the mailbox that is the breadcrumb, and
/// what `mailbox::titlebar` adds at its end, or `reader` while a conversation is open.
pub fn titlebar(ui: &Ui, look: Look, cx: &mut Cx<Ui>, layer: &mut Vec<El>) -> El {
    match nav::page(ui) {
        Page::Mailbox => row()
            .items_center()
            .child(breadcrumb::breadcrumb(ui, look, cx).key("breadcrumb"))
            .children(match ui.main().reader {
                Some(_) => reader::titlebar_actions(ui, look, cx, layer)
                    .map(|actions| actions.key("conversation-actions")),
                None => Some(mailbox::titlebar(ui, look, cx, layer).key("mailbox-actions")),
            }),
        Page::Compose => compose::titlebar(ui, look, cx, layer),
        Page::Scheduled if scheduled::is_editing(ui) => compose::titlebar(ui, look, cx, layer),
        Page::Scheduled => scheduled::titlebar(ui, look, cx, layer),
        Page::Templates => templates::titlebar(ui, look, cx, layer),
    }
}

/// The main window: the sidebar beside the content column, and the search bar over both. Every page
/// scrolls itself, so the column only clips it.
pub fn view(ui: &Ui, look: Look, cx: &mut Cx<Ui>, layer: &mut Vec<El>) -> El {
    ui.main().shell.tips.begin_page();
    let sidebar = sidebar::sidebar(ui, look, cx, layer);
    let strip = titlebar::content_strip(ui, look, cx, layer);
    let page = content(ui, look, cx, layer);
    search::bar(ui, look, cx, layer);
    let column = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .items_stretch()
        .child(strip)
        .child(
            col()
                .key("content")
                .role("main")
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .items_stretch()
                .clip_x()
                .clip_y()
                .child(page.grow(1.0).shrink().min_h(0.0)),
        );
    row()
        .key("shell")
        .w_full()
        .h_full()
        .items_stretch()
        .fill(look.theme.background)
        .child(sidebar)
        .child(column)
}

/// `AppToggleSidebar` and `AppAddAccount`.
pub(crate) fn enabled(_ui: &Ui, _command: Command) -> bool {
    true
}

pub(crate) fn run(ui: &mut Ui, command: Command, tx: &mut Tx) {
    match command {
        Command::AppToggleSidebar => toggle_sidebar(ui, tx),
        _ => add_account(ui, tx),
    }
}
