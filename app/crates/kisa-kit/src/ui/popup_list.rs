//! The list that menus, selects and suggestions share: its panel and its rows.
//! Port of `components/ui/popup-styles.ts`.

use crate::font;
use crate::icons::lucide::CHECK;
use crate::look::Look;
use crate::paint::{hairline, radius, shadow, shadows};
use crate::theme::pct;
use rune::{El, IntoTextStr, ScrollSpec, col, el, icon, row, text};

/// The height of a row whose text takes one line.
pub const ROW: f32 = 28.0;
/// The room around the rows.
pub const PADDING: f32 = 4.0;

/// The box around the rows. They scroll once it is less high than they are,
/// which `El::anchored_fit` and [`fit_height`] bring about.
pub fn list_panel(look: Look, rows: El) -> El {
    let theme = look.theme;
    let scroller = col()
        .key("rows")
        .w_full()
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .scroll_margin(PADDING)
        .clip_rounded(radius::LG)
        .child(rows.w_full().padding(PADDING));
    shadows(
        hairline(
            col()
                .shrink()
                .min_h(0.0)
                .items_stretch()
                .radius(radius::LG)
                .fill(theme.popover),
            theme.foreground,
        ),
        shadow::MD,
    )
    .child(scroller)
}

/// The most a list can take in the window, `--available-height` when it has
/// the whole of it.
pub fn fit_height(look: Look) -> f32 {
    (look.window.1 - 16.0).max(ROW)
}

/// A row, without its behaviour. Pointer and keys share one highlight.
pub fn list_row(look: Look) -> El {
    bare_row().focus_highlight(highlight(look))
}

/// A row of a list whose highlight is in the screen's state, because the focus
/// stays in a text field beside it.
pub fn picked_row(look: Look, highlighted: bool) -> El {
    let row = bare_row();
    if highlighted {
        row.fill(highlight(look))
    } else {
        row
    }
}

fn bare_row() -> El {
    row()
        .w_full()
        .min_h(ROW)
        .items_center()
        .gap(8.0)
        .px(8.0)
        .py(4.0)
        .radius(radius::MD)
}

pub(crate) fn highlight(look: Look) -> rune::Color {
    pct(look.theme.foreground, 0.1)
}

/// The text of a row. It wraps rather than run out of the list.
pub fn row_text(look: Look, content: impl IntoTextStr) -> El {
    text(content)
        .font(font::XS_RELAXED)
        .color(look.theme.popover_foreground)
        .wrap()
        .shrink()
        .min_w(0.0)
        .a11y_hidden()
}

/// The tick at the end of the chosen row, over its 32 points of end padding.
pub fn row_check(look: Look) -> El {
    row()
        .pin(None, Some(0.0), Some(8.0), Some(0.0))
        .items_center()
        .inert()
        .a11y_hidden()
        .child(icon(&CHECK, 14.0).color(look.theme.popover_foreground))
}

/// The name over a group of rows. The group itself carries it for assistive
/// technology.
pub fn group_label(look: Look, name: &str) -> El {
    row().px(8.0).py(6.0).a11y_hidden().child(
        text(name.to_owned())
            .font(font::XS)
            .color(look.theme.muted_foreground),
    )
}

/// The line between two groups. It reaches both edges of the panel.
pub fn list_separator(look: Look) -> El {
    el().role("separator")
        .h(1.0)
        .ml(-PADDING)
        .mr(-PADDING)
        .my(4.0)
        .fill(pct(look.theme.foreground, 0.05))
}
