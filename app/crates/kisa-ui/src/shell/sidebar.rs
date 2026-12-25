//! The sidebar's frame, its width, and what stands in it from top to bottom.
//!
//! Hidden, it stays built at no width, so that its scroll position is still there when it comes back,
//! and its rows keep their width while it closes.

use super::accounts::accounts;
use super::favorites::{self, favorites};
use super::footer::footer;
use super::row::{Art, Row, Trailing};
use super::search_row::search_row;
use super::style_notice::style_notice;
use super::titlebar::{AFTER_NAME, NAME, sidebar_strip};
use crate::hotkeys::Command;
use crate::nav::{self, Page};
use crate::prefs::{DEFAULT_SIDEBAR_WIDTH, MAX_SIDEBAR_WIDTH, MIN_SIDEBAR_WIDTH};
use crate::ui::Ui;
use kisa_kit::Look;
use kisa_kit::collapse::collapsible_width;
use kisa_kit::icons::lucide::CALENDAR_CLOCK;
use kisa_kit::motion::secs;
use kisa_kit::scroll_fade::{FadeSize, scroll_fade_y};
use kisa_kit::ui::scroll_area::{BarLook, scroll_area};
use kisa_kit::ui::splitter::Splitter;
use rune::{Anim, Cx, El, ScrollSpec, col, row};

/// The whole sidebar, for telling whether the keyboard is in it.
pub const SIDEBAR: &str = "sidebar";
const PANEL: &str = "sidebar-panel";
const NAV: &str = "sidebar-nav";
const FADE: f32 = 12.0;

pub fn sidebar(ui: &Ui, look: Look, cx: &mut Cx<Ui>, layer: &mut Vec<El>) -> El {
    let shell = &ui.main().shell;
    let is_open = ui.prefs.sidebar_open();
    let least = least_width(cx);
    let width = shell
        .width
        .unwrap_or_else(|| ui.prefs.sidebar_width())
        .max(least);
    // Only showing and hiding ease. The panel takes every other width at once, and so must its frame.
    let anim = if shell.is_easing {
        look.motion.motion_tween(secs::SIDEBAR)
    } else {
        Anim::INSTANT
    };

    let theme = look.theme;
    let panel = col()
        .key(PANEL)
        .items_stretch()
        .fill(theme.sidebar)
        .border_sides([0.0, 1.0, 0.0, 0.0], theme.sidebar_border)
        .border_layout()
        .child(sidebar_strip(ui, look, cx, layer))
        .child(search_row(ui, look, layer))
        .child(navigation(ui, look, cx, layer))
        .child(style_notice(ui, look))
        .child(footer(ui, look, layer));
    let frame = collapsible_width(is_open, width, anim, panel)
        .key(SIDEBAR)
        .role("complementary")
        .label("Sidebar");
    let splitter = is_open.then(|| {
        Splitter::new(
            "sidebar-edge",
            "Resize sidebar",
            width,
            DEFAULT_SIDEBAR_WIDTH,
        )
        .range(least, MAX_SIDEBAR_WIDTH)
        .step(16.0)
        .on_change(|ui: &mut Ui, width, _| {
            let shell = &mut ui.main_mut().shell;
            shell.width = Some(width);
            shell.is_easing = false;
        })
        .on_commit(|ui: &mut Ui, width, _| {
            ui.main_mut().shell.width = None;
            ui.prefs.set_sidebar_width(width);
        })
        .build(look, &shell.splitter, |ui: &mut Ui| {
            &mut ui.main_mut().shell.splitter
        })
    });
    // Over the content column, into which half of the splitter reaches, and nothing else: `raise`
    // would put it over dialogs too.
    row()
        .h_full()
        .paint_order(1)
        .child(frame)
        .children(splitter)
}

/// The narrowest it can be with the titlebar strip in it, whose length depends on the window's own
/// buttons and on the font. Unknown until the strip has been laid out once.
fn least_width(cx: &mut Cx<Ui>) -> f32 {
    let name_end = cx.window_layout_with(NAME, |rect| rect[0] + rect[2]);
    let start = cx.window_layout_with(PANEL, |rect| rect[0]);
    let (Some(name_end), Some(start)) = (name_end, start) else {
        return MIN_SIDEBAR_WIDTH;
    };
    (name_end - start + AFTER_NAME)
        .ceil()
        .clamp(MIN_SIDEBAR_WIDTH, MAX_SIDEBAR_WIDTH)
}

fn navigation(ui: &Ui, look: Look, cx: &mut Cx<Ui>, layer: &mut Vec<El>) -> El {
    let shell = &ui.main().shell;
    let list = col()
        .key(NAV)
        .role("navigation")
        .label("Mailboxes and accounts")
        .scroll(ScrollSpec::default())
        // A row the keyboard comes to clears the fades.
        .scroll_margin(20.0)
        .items_stretch()
        .pt(4.0)
        .px(8.0)
        .pb(8.0)
        .child(favorites(ui, look, layer))
        .child(
            col()
                .items_stretch()
                .gap(favorites::AFTER)
                .children(scheduled(ui, look, layer))
                .child(accounts(ui, look, cx, layer)),
        );
    let list = scroll_fade_y(
        look,
        list,
        shell.nav_fades,
        [FadeSize::Points(FADE); 2],
        |ui: &mut Ui| &mut ui.main_mut().shell.nav_fades,
    );
    scroll_area(look, NAV, &shell.nav_bar, BarLook::Plain, list)
        .grow(1.0)
        .shrink()
}

/// Only while something is scheduled, or its page is open.
fn scheduled(ui: &Ui, look: Look, layer: &mut Vec<El>) -> Option<El> {
    if !nav::shows_scheduled(ui) {
        return None;
    }
    let count = ui.data.scheduled.count();
    let name = match count {
        0 => "Scheduled".to_owned(),
        1 => "Scheduled, 1 email needs attention".to_owned(),
        _ => format!("Scheduled, {count} emails need attention"),
    };
    let mut item = Row::new("scheduled", "Scheduled", Art::Icon(&CALENDAR_CLOCK))
        .name(name)
        .command(Some(Command::AppOpenScheduled))
        .current(nav::page(ui) == Page::Scheduled)
        .trailing(Trailing::Attention(count));
    if count > 0 {
        item = item.details(vec![format!("{count} need attention")]);
    }
    Some(item.build(ui, look, layer, |ui: &mut Ui, tx| {
        nav::toggle_page(ui, Page::Scheduled, tx);
    }))
}
