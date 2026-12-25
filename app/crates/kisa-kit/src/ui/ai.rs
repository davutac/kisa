//! The light of AI. There is one, wherever AI is offered or at work: only what it runs around differs.

use crate::look::Look;
use crate::motion::secs;
use crate::theme::pct;
use rune::{Color, Easing, El, LoopSpec, el, oklch, row};
use std::f32::consts::FRAC_PI_2;

/// What the light does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiLight {
    /// AI cannot be used here: only the content is left.
    Off,
    Resting,
    /// AI is at it: quicker and brighter.
    Working,
}

/// What the light runs around.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AiShape {
    /// A button or a group of them with this radius, which is its `hover_group`.
    Button(f32),
    /// A part that reaches from one side of its card to the other. It has no sides of its own, so the
    /// light fades out before them. The lines are there already: under it its own, and over it that of
    /// what comes before.
    Part,
}

/// A light that runs along the edge of something, and only there. Lies under the content.
pub fn ai_light(look: Look, shape: AiShape, light: AiLight) -> El {
    let theme = look.theme;
    if light == AiLight::Off {
        return cover().a11y_hidden();
    }
    let line = Some(1.0);
    let face = el().fill(theme.card);
    let running = running(look, light == AiLight::Working);
    let edge = match shape {
        AiShape::Button(radius) => {
            let curve = look.motion.css_transition(secs::DEFAULT);
            // `color-mix(in oklch, card 94%, accent)`, both greys to the eye.
            let hovered = theme.pick(oklch(0.995_68, 0.000_24, 260.0), oklch(0.208_84, 0.0, 0.0));
            let face = face
                .pin(line, line, line, line)
                .radius((radius - 1.0).max(0.0))
                .group_fill(hovered)
                .group_motion(curve, curve);
            cover()
                .clip_rounded(radius)
                .radius(radius)
                .fill(theme.border)
                .child(running)
                .child(face)
        }
        AiShape::Part => el()
            .pin(Some(0.0), Some(-1.0), Some(0.0), Some(0.0))
            // Of `clip_x` and `clip_y` Rune keeps the last only. This one clips on all sides.
            .clip_rounded(0.0)
            .child(running.mask_fade_x(0.2, 0.2))
            .child(face.pin(Some(0.0), line, Some(0.0), line)),
    };
    edge.inert().a11y_hidden()
}

/// Both paces are there all the time, so that one fades into the other instead of jumping.
fn running(look: Look, is_working: bool) -> El {
    let pace = |key, secs, strength, is_on: bool| {
        around(look, secs, strength)
            .key(key)
            .animated_changes()
            .opacity(if is_on { 1.0 } else { 0.0 })
            .opacity_motion(look.motion.css_safe(0.4, Easing::EASE_IN_OUT))
    };
    cover()
        .child(pace("resting", 6.0, 0.6, !is_working))
        .child(pace("working", 1.8, 1.0, is_working))
}

/// One light on its way around: to the right above, and back below. With less motion it stays above, in
/// the middle.
///
/// Each half passes a side at the moment the other does, so the light turns the corner. The way back
/// is in two pieces, because it is in the middle when the way there starts again: one takes over
/// where the other ends.
fn around(look: Look, secs: f64, strength: f32) -> El {
    let half = |key, (above, below), from: f32, to: f32| {
        let light = over(row())
            .key(key)
            .justify_center()
            .items_stretch()
            .mask_fade_y(above, below)
            .child(
                el().w_frac(0.9)
                    .max_w(520.0)
                    .linear_gradient(FRAC_PI_2, bright(look, strength)),
            );
        if look.motion.full() {
            // In widths of its own.
            let way = LoopSpec::slide(secs, [from, 0.0], [to, 0.0]);
            light.looping(way.easing(Easing::LINEAR))
        } else {
            light
        }
    };
    let there = (0.0, 0.7);
    let back = (0.7, 0.0);
    let way = cover().child(half("there", there, -1.0, 1.0));
    if !look.motion.full() {
        return way;
    }
    way.child(half("back", back, 2.0, 0.0))
        .child(half("back-on", back, 0.0, -2.0))
}

/// Brightest in the middle and nothing at the ends.
fn bright(look: Look, strength: f32) -> [(f32, Color); 7] {
    [
        (0.0, 0.0),
        (0.2, 0.12),
        (0.36, 0.5),
        (0.5, 1.0),
        (0.64, 0.5),
        (0.8, 0.12),
        (1.0, 0.0),
    ]
    .map(|(at, share)| (at, pct(look.theme.primary, share * strength)))
}

fn cover() -> El {
    over(el())
}

fn over(el: El) -> El {
    el.pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
}
