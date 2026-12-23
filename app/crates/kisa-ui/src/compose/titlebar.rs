//! What stands over the form: "New email", or the way back from a scheduled one, and the actions.

use super::actions;
use crate::hotkeys::{self, Command};
use crate::shell::{page_titlebar, title_actions};
use crate::ui::Ui;
use kisa_kit::icons::{self, lucide::CALENDAR_CLOCK};
use kisa_kit::motion::secs;
use kisa_kit::paint::radius;
use kisa_kit::theme::pct;
use kisa_kit::{Look, font};
use rune::{Cx, El, Tx, row, text};

/// The title's widths up to which its first step is an icon, and up to which that stands alone.
const ICON_ONLY: f32 = 176.0;
const ALONE: f32 = 80.0;
const TITLE: &str = "compose-title";

pub(super) fn view(ui: &Ui, look: Look, cx: &mut Cx<Ui>, layer: &mut Vec<El>) -> El {
    let actions = actions::view(ui, look, cx, layer);
    if ui.main().compose.scheduled.is_none() {
        return page_titlebar(look, "New email", actions);
    }
    row()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .items_center()
        .gap(12.0)
        .pl(16.0)
        .child(scheduled_title(ui, look, cx))
        .child(title_actions(actions))
}

/// Scheduled, which leaves the form as Escape does, then the subject.
fn scheduled_title(ui: &Ui, look: Look, cx: &mut Cx<Ui>) -> El {
    let theme = look.theme;
    let width = cx.layout_with(TITLE, |rect| rect[2]).unwrap_or(f32::MAX);
    let compose = &ui.main().compose;
    let curve = look.motion.css_transition(secs::DEFAULT);
    let inked = |el: El| {
        el.color(theme.muted_foreground)
            .group_color(theme.foreground)
            .group_motion(curve, curve)
    };
    let face = row()
        .key("compose-back")
        .center()
        .radius(radius::SM)
        .hover_group_pointer()
        .focus_ring(2.0, -2.0, theme.ring)
        .no_window_drag();
    let face = if width > ICON_ONLY {
        face.child(inked(text("Scheduled").font(font::SM)))
    } else {
        face.size(24.0, 24.0)
            .child(inked(icons::stroke(&CALENDAR_CLOCK, 16.0, 2.0)))
    };
    let back = rune_headless::Button::new(face)
        .label("Back to Scheduled")
        .disabled(compose.letter.is_busy())
        .on_press(|ui: &mut Ui, tx: &mut Tx| super::close(ui, tx))
        .build();
    let command = Command::ComposerClose;
    let back = hotkeys::help(ui, back, "Back to Scheduled", command, None);
    let subject = compose.letter.subject.text.trim();
    let subject = if subject.is_empty() {
        "Scheduled email"
    } else {
        subject
    };
    let title = row()
        .key(TITLE)
        .role("heading")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .items_center()
        .gap(8.0)
        .child(back);
    if width <= ALONE {
        return title.label(subject.to_owned());
    }
    title
        .child(
            text("/")
                .font(font::SM)
                .color(pct(theme.muted_foreground, 0.7))
                .px(2.0)
                .a11y_hidden(),
        )
        .child(
            text(subject.to_owned())
                .font(font::semibold(font::SM))
                .color(theme.foreground)
                .truncate()
                .shrink()
                .min_w(0.0)
                .help_when_truncated(subject),
        )
}
