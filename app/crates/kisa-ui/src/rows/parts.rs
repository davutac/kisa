//! What every row draws the same: the line that marks the current one, the buttons it slides away
//! from, and its attachments.

use kisa_kit::island::fade;
use kisa_kit::paint::radius;
use kisa_kit::theme::pct;
use kisa_kit::ui::badge::count;
use kisa_kit::{Look, font};
use rune::{AnimExt, El, el, row, text};

/// The width of a column of buttons.
pub(crate) const COLUMN: f32 = 48.0;
/// The row makes room for its buttons, or takes it back.
pub(crate) const SLIDE: f32 = 0.26;
const FADE: f32 = 0.18;
const DELAY: f32 = 0.05;
/// How many attachments a row names.
const SHOWN: usize = 3;

/// The line at the start of the current row.
pub(crate) fn current_mark(look: Look) -> El {
    el().pin(Some(0.0), Some(0.0), None, Some(0.0))
        .w(2.0)
        .fill(pct(look.theme.foreground, 0.65))
        .inert()
}

/// The line between a row's words and the buttons beside them, at either end.
pub(crate) fn divider(look: Look) -> El {
    el().w(1.0).fill(pct(look.theme.border, 0.6)).inert()
}

/// The buttons at the end of a row, which `Widths::uncover` puts under it. `columns` is how many
/// stand in each column, from left to right: a line goes between any two, and before the first.
pub(crate) fn actions(look: Look, height: f32, columns: &[usize], panel: El) -> El {
    let shell = el()
        .key("actions")
        .pin(None, Some(0.0), Some(0.0), None)
        .size(COLUMN * columns.len() as f32, height);
    // Over the shade of a button under the pointer.
    let lines = columns.iter().enumerate().flat_map(|(column, &buttons)| {
        let left = COLUMN * column as f32;
        let beside = divider(look)
            .pin(Some(left), Some(0.0), None, None)
            .h(height);
        let each = height / buttons as f32;
        let between = (1..buttons).map(move |button| {
            divider(look)
                .pin(Some(left), Some((each * button as f32).round()), None, None)
                .size(COLUMN, 1.0)
        });
        std::iter::once(beside).chain(between)
    });
    let panel = panel.children(lines);
    fade(shell, look.motion.motion_tween(FADE).delay(DELAY), panel)
}

/// A row's attachments: the first few, and how many more there are. `pill` draws one by its index.
pub(crate) fn attachments<T>(look: Look, all: &[T], pill: impl Fn(usize, &T) -> El) -> Option<El> {
    if all.is_empty() {
        return None;
    }
    let shown = all.iter().take(SHOWN).enumerate();
    let mut line = row()
        .label("Attachments")
        .role("group")
        .w_full()
        .min_w(0.0)
        .pt(4.0)
        .items_center()
        .gap(6.0)
        .children(shown.map(|(index, one)| pill(index, one)));
    let more = all.len().saturating_sub(SHOWN);
    if more > 0 {
        let plural = if more == 1 { "" } else { "s" };
        let badge = count(look, format!("+{more}"));
        line = line.child(badge.label(format!("{more} more attachment{plural}")));
    }
    Some(line)
}

/// The frame of one attachment, for [`file_words`].
pub(crate) fn file_frame(look: Look) -> El {
    row()
        .h(24.0)
        .max_w(256.0)
        .shrink()
        .min_w(0.0)
        .items_center()
        .gap(6.0)
        .radius(radius::SM)
        .border(1.0, look.theme.border)
}

/// An attachment's icon, its name and what kind of file it is.
pub(crate) fn file_words(look: Look, art: El, name: &str, kind: &str) -> [El; 3] {
    let theme = look.theme;
    let ink = pct(theme.foreground, 0.8);
    let name = text(name.to_owned())
        .font(font::medium(font::XS))
        .color(ink)
        .truncate()
        .shrink()
        .min_w(0.0);
    let small = font::sized(10.0, font::leading::RELAXED);
    let kind = row()
        .h(15.0)
        .items_center()
        .pl(7.0)
        .border_sides([0.0, 0.0, 0.0, 1.0], theme.border)
        .child(
            text(kind.to_owned())
                .font(font::wide(font::semibold(small)))
                .color(theme.muted_foreground),
        );
    [art.color(ink), name, kind]
}
