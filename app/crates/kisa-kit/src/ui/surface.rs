//! Fills shared by several controls, and how they change.

use crate::island::shown;
use crate::look::Look;
use crate::motion::secs;
use crate::theme::pct;
use rune::{Color, El, Transition, el};

/// `bg-input/20 dark:bg-input/30`: fields, select triggers, outline buttons.
pub fn field_fill(look: Look) -> Color {
    pct(look.theme.input, look.theme.pick(0.2, 0.3))
}

/// The ring of a field that holds something wrong.
pub fn invalid_ring(look: Look) -> Color {
    pct(look.theme.destructive, look.theme.pick(0.2, 0.4))
}

/// A colour that comes and goes over the control's own fill in 150 ms. Fading
/// one layer over another gives the colours of CSS's `transition-colors`
/// exactly, so state-driven fills use this instead of a `Live<Color>`.
/// Goes first among the control's children.
pub fn tint(look: Look, radius: f32, color: Color, on: bool) -> El {
    shown(
        el().key("tint")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .radius(radius)
            .fill(color)
            .transition(Transition::none()),
        on,
        look.motion.css_transition(secs::DEFAULT),
    )
    .inert()
    .a11y_hidden()
}

/// `disabled:opacity-50`. The control's own children must be `island::still`.
pub fn dimmed(look: Look, el: El, disabled: bool) -> El {
    el.animated_changes()
        .transition(Transition::none())
        .opacity(if disabled { 0.5 } else { 1.0 })
        .opacity_motion(look.motion.css_transition(secs::DEFAULT))
}

/// Room to press around a small control, `after:-inset-x-3 after:-inset-y-2`.
pub fn wider_target() -> El {
    el().key("target")
        .pin(Some(-12.0), Some(-8.0), Some(-12.0), Some(-8.0))
        .hit()
        .a11y_hidden()
}
