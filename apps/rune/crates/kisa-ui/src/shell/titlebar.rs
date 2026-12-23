//! The strips along the top of the main window. The sidebar has one and the content column another;
//! with the sidebar hidden, the column's holds the shell's buttons too.

use super::buttons::{Strip, history, new_email, sidebar_toggle};
use super::index_button::index_button;
use super::titlebar;
use crate::ui::Ui;
use crate::windows::{TITLEBAR_HEIGHT, TRAFFIC_LIGHTS};
use kisa_kit::{Look, font};
use rune::{ChromeInsets, Cx, El, row, text};

/// What the page puts in the middle. Its width tells the breadcrumb how much fits.
pub const SLOT: &str = "titlebar-slot";
/// The least a strip keeps free where the window has no buttons of its own.
const EDGE: f32 = 8.0;

/// A titlebar's box. It moves the window wherever it holds no control.
fn strip() -> El {
    row()
        .w_full()
        .h(TITLEBAR_HEIGHT)
        .items_center()
        .gap(8.0)
        .window_drag()
}

/// Whichever of the window's own buttons a strip has beside it. The macOS ones keep as much room
/// after them as they have before.
fn insets(cx: &mut Cx<Ui>) -> (f32, f32) {
    let ChromeInsets {
        mut leading,
        trailing,
        ..
    } = cx.chrome_insets();
    if cfg!(target_os = "macos") && leading > 0.0 {
        leading += TRAFFIC_LIGHTS.0;
    }
    (leading.max(EDGE), trailing.max(EDGE))
}

/// The app's name between the sidebar's own button and the ways back and forward. The name never
/// truncates: the sidebar is not made narrower than this strip needs (`sidebar::least_width`).
pub fn sidebar_strip(ui: &Ui, look: Look, cx: &mut Cx<Ui>, layer: &mut Vec<El>) -> El {
    let (leading, _) = insets(cx);
    strip()
        .pl(leading)
        .pr(EDGE)
        .child(sidebar_toggle(ui, look, layer, Strip::Sidebar).no_window_drag())
        .child(
            text("Kisa")
                .key(NAME)
                .font(font::tight(font::semibold(font::SM)))
                .color(look.theme.foreground),
        )
        .child(rune::el().grow(1.0))
        .child(row().items_center().no_window_drag().children(history(
            ui,
            look,
            layer,
            Strip::Sidebar,
        )))
}

pub const NAME: &str = "app-name";
/// What the sidebar's strip needs after the name: a gap, the two buttons, its end and the border.
pub const AFTER_NAME: f32 = 8.0 + 2.0 * 28.0 + EDGE + 1.0;

pub fn content_strip(ui: &Ui, look: Look, cx: &mut Cx<Ui>, layer: &mut Vec<El>) -> El {
    let (leading, trailing) = insets(cx);
    let is_sidebar_open = ui.prefs.sidebar_open();
    let mut strip = strip()
        .role("banner")
        .fill(look.theme.background)
        .pr(trailing);
    if !is_sidebar_open {
        strip = strip.pl(leading).child(
            row()
                .items_center()
                .gap(4.0)
                .no_window_drag()
                .child(sidebar_toggle(ui, look, layer, Strip::Content))
                .children(history(ui, look, layer, Strip::Content))
                .child(new_email(ui, look, layer, Strip::Content)),
        );
    }
    let page = titlebar(ui, look, cx, layer);
    strip
        .child(
            row()
                .key(SLOT)
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .items_center()
                .child(page.grow(1.0).shrink().min_w(0.0)),
        )
        .child(
            row()
                .items_center()
                .no_window_drag()
                .children(index_button(ui, look, layer)),
        )
}

/// A page's title and, at the end, what it can do. The title moves the window like the rest of the
/// strip. For the `titlebar` of a page's module.
pub fn page_titlebar(look: Look, title: impl Into<String>, actions: Vec<El>) -> El {
    let title = text(title.into())
        .font(font::medium(font::SM))
        .color(look.theme.foreground)
        .truncate()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .role("heading");
    let page = row()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .items_center()
        .gap(12.0)
        .pl(16.0)
        .child(title);
    if actions.is_empty() {
        return page;
    }
    page.child(title_actions(actions))
}

/// Buttons in the titlebar, which do not move the window.
pub fn title_actions(actions: Vec<El>) -> El {
    row()
        .items_center()
        .gap(4.0)
        .no_window_drag()
        .children(actions)
}
