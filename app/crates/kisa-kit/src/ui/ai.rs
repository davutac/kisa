//! The slowly turning edge and soft glow around the AI buttons.

use crate::look::Look;
use crate::motion::secs;
use crate::theme::pct;
use rune::{Color, El, LoopSpec, Shadow, el, oklch};

fn glow(color: Color, blur: f32) -> Shadow {
    Shadow {
        x: 0.0,
        y: 0.0,
        blur,
        spread: 0.0,
        color,
        inset: false,
    }
}

/// Lies under the content of an element that is its `hover_group`. Disabled,
/// only the content is left.
pub fn ai_surface(look: Look, radius: f32, disabled: bool) -> El {
    let theme = look.theme;
    let cover = || el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
    if disabled {
        return cover().a11y_hidden();
    }
    let curve = look.motion.css_transition(secs::DEFAULT);
    let halo = |color, blur, rest, hovered| {
        cover()
            .radius(radius)
            .box_shadow(glow(color, blur))
            .shadow_outside()
            .group_opacity(rest, hovered)
            .group_motion(curve, curve)
    };
    // `color-mix(in oklch, card 94%, accent)`, both greys to the eye.
    let card_hover = theme.pick(oklch(0.995_68, 0.000_24, 260.0), oklch(0.208_84, 0.0, 0.0));
    // Twice as wide as the button and square, so that it covers the corners at
    // every angle.
    let sweep = el()
        .key(if look.motion.full() {
            "sweep"
        } else {
            "sweep-still"
        })
        .w_frac(2.0)
        .aspect_ratio(1.0)
        .conic_gradient(
            [0.5, 0.5],
            0.0,
            [
                (0.0, theme.primary),
                (1.0 / 3.0, theme.secondary),
                (2.0 / 3.0, theme.accent),
                (1.0, theme.primary),
            ],
        );
    let sweep = if look.motion.full() {
        sweep.looping(LoopSpec::rotation(5.0))
    } else {
        sweep
    };

    cover()
        .inert()
        .a11y_hidden()
        .child(halo(pct(theme.primary, 0.08), 8.0, 1.0, 0.0))
        .child(halo(pct(theme.primary, 0.14), 12.0, 0.0, 1.0))
        .child(
            cover()
                .clip_rounded(radius)
                .radius(radius)
                .center()
                .child(sweep),
        )
        .child(
            el().pin(Some(1.0), Some(1.0), Some(1.0), Some(1.0))
                .radius(radius)
                .fill(theme.card)
                .group_fill(card_hover)
                .group_motion(curve, curve),
        )
}
