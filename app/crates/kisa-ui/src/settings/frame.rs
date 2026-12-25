//! The dialog itself: its size, its header, and the page in it.

use super::rows::at_end;
use super::{
    Page, SCROLLER, account, ai, close, data, general, nav, page, shortcuts, state, styles,
};
use crate::hotkeys;
use crate::ui::Ui;
use crate::windows::{MAIN, TITLEBAR_HEIGHT};
use kisa_kit::icons::lucide::X;
use kisa_kit::paint::{hairline, radius};
use kisa_kit::popup::{dialog_backdrop, dialog_layer, dialog_panel};
use kisa_kit::scroll_fade::{FadeSize, scroll_fade_y};
use kisa_kit::ui::button::{Button, Size};
use kisa_kit::ui::scroll_area::{BarLook, scroll_area};
use kisa_kit::{Look, font};
use rune::{Cx, El, ScrollSpec, Tx, col, el, row, text};
use rune_headless::Dialog;

/// What stays free over and under the dialog, besides the titlebar.
const OVER: f32 = 12.0;
const BESIDE: f32 = 24.0;
const WIDEST: f32 = 1152.0;
const HIGHEST: f32 = 864.0;
const HEADER: f32 = 48.0;

/// The dialog, while it is open.
pub(crate) fn dialog(ui: &Ui, look: Look, _cx: &mut Cx<Ui>, layer: &mut Vec<El>) {
    if !super::is_open(ui) {
        return;
    }
    let theme = look.theme;
    let (width, height) = look.window;
    // Popups of the page lie over the dialog, so they are mounted after it.
    let mut above = Vec::new();
    let content = content(ui, look, &mut above);
    let (column, panel) = nav::nav(ui, look, content);

    let body = row()
        .items_stretch()
        .grow(1.0)
        .min_h(0.0)
        // Its corners cut the column's.
        .radius(radius::XL)
        .clip_rounded(radius::XL)
        .child(column)
        .child(
            col()
                .items_stretch()
                .grow(1.0)
                .flex_basis(0.0)
                .min_w(0.0)
                .min_h(0.0)
                .child(header(ui, look))
                .child(panel.items_stretch().grow(1.0).flex_basis(0.0).min_h(0.0)),
        );
    let sheet = hairline(
        col()
            .items_stretch()
            .w((width - 2.0 * BESIDE).min(WIDEST))
            .h((height - 2.0 * (TITLEBAR_HEIGHT + OVER)).min(HIGHEST))
            .radius(radius::XL)
            .fill(theme.background),
        theme.foreground,
    )
    // A press between the controls must not take the focus from them.
    .child(Dialog::focus_shield())
    .child(body);
    Dialog::new("settings")
        .open(true)
        .label("Settings")
        .scrim(dialog_backdrop(look))
        .layer_box(dialog_layer(look))
        .content(hotkeys::listen(dialog_panel(sheet), MAIN))
        .on_close_tx(|ui: &mut Ui, tx: &mut Tx| close(ui, tx))
        .build(layer);
    layer.append(&mut above);
}

fn side(look: Look) -> f32 {
    if look.md { 40.0 } else { 24.0 }
}

fn header(ui: &Ui, look: Look) -> El {
    let theme = look.theme;
    let muted = |label: &str| {
        text(label.to_owned())
            .font(font::SM)
            .color(theme.muted_foreground)
    };
    row()
        .h(HEADER)
        .items_center()
        .gap(8.0)
        .pl(side(look))
        .pr(8.0)
        // The line under it is part of its height.
        .pb(1.0)
        .child(muted("Settings").role("heading").level(2))
        .child(muted("/").a11y_hidden())
        .child(
            text(page(ui).label().to_owned())
                .font(font::medium(font::SM))
                .color(theme.popover_foreground)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
        .child(at_end(
            Button::icon_only("settings-close", "Close settings", &X)
                .size(Size::Icon)
                .on_press(|ui: &mut Ui, tx: &mut Tx| close(ui, tx))
                .build(look),
        ))
        .child(
            el().pin(Some(0.0), None, Some(0.0), Some(0.0))
                .h(1.0)
                .fill(theme.border)
                .inert(),
        )
}

/// The page, which scrolls by itself, so that a new one starts at its top.
fn content(ui: &Ui, look: Look, layer: &mut Vec<El>) -> El {
    let page = match page(ui) {
        Page::General => general::page(ui, look, layer),
        // It has a bar that stays over what scrolls.
        Page::Shortcuts => return shortcuts::page(ui, look, layer),
        Page::AiWriting => ai::page(ui, look, layer),
        Page::WritingStyle => styles::page(ui, look, layer),
        Page::Data => data::page(ui, look, layer),
        Page::Account(account_id) => account::page(ui, look, account_id, layer),
    };
    col().child(scroller(
        ui,
        look,
        [FadeSize::Auto; 2],
        col()
            .items_stretch()
            .px(side(look))
            .pt(32.0)
            .pb(48.0)
            .child(page),
    ))
}

/// Lets `content` scroll in what is left of the page's height.
pub(super) fn scroller(ui: &Ui, look: Look, fades: [FadeSize; 2], content: El) -> El {
    let view = &ui.main().settings.view;
    let list = scroll_fade_y(
        look,
        content.key(SCROLLER).scroll(ScrollSpec::default()),
        view.fades,
        fades,
        |ui: &mut Ui| &mut state(ui).view.fades,
    );
    scroll_area(look, SCROLLER, &view.bar, BarLook::Plain, list)
        .grow(1.0)
        .flex_basis(0.0)
}

pub(super) fn page_side(look: Look) -> f32 {
    side(look)
}
