//! Radii, shadows and rings: Tailwind's scales as Kisa sets them.

use crate::theme::pct;
use rune::{Color, El, Shadow, el};

/// `--radius` is .825rem; the rest are its multiples in `main.css`. All are
/// plain circular arcs, never `continuous_corners`. For `rounded-full` pass
/// half the height.
pub mod radius {
    pub const SM: f32 = 7.92;
    pub const MD: f32 = 10.56;
    pub const LG: f32 = 13.2;
    pub const XL: f32 = 18.48;
    pub const XL2: f32 = 23.76;
    pub const XL3: f32 = 29.04;
}

const fn layer(y: f32, blur: f32, spread: f32, alpha: f32) -> Shadow {
    Shadow {
        x: 0.0,
        y,
        blur,
        spread,
        color: Color {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: alpha,
        },
        inset: false,
    }
}

/// Tailwind 4's `shadow-*`, one entry per CSS layer.
pub mod shadow {
    use super::layer;
    use rune::Shadow;

    pub const XS: &[Shadow] = &[layer(1.0, 2.0, 0.0, 0.05)];
    pub const SM: &[Shadow] = &[layer(1.0, 3.0, 0.0, 0.1), layer(1.0, 2.0, -1.0, 0.1)];
    pub const MD: &[Shadow] = &[layer(4.0, 6.0, -1.0, 0.1), layer(2.0, 4.0, -2.0, 0.1)];
    pub const LG: &[Shadow] = &[layer(10.0, 15.0, -3.0, 0.1), layer(4.0, 6.0, -4.0, 0.1)];
    pub const XL2: &[Shadow] = &[layer(25.0, 50.0, -12.0, 0.25)];
}

/// CSS `box-shadow` with every layer of one of the [`shadow`] sets. Like CSS,
/// nothing is drawn under the box itself, so a translucent fill stays clean.
pub fn shadows(el: El, layers: &[Shadow]) -> El {
    layers
        .iter()
        .fold(el, |el, layer| el.box_shadow(*layer))
        .shadow_outside()
}

/// Rounds a card off by painting `around`, the colour it lies on, over its corners. It goes last into
/// a card that has a plain clip.
///
/// A card that can hold a web view and be scrolled needs this in place of `clip_rounded` or
/// `clip_corners`: where a scroller cuts through such a clip, Rune draws all that is in it into a
/// layer of its own, and no web view is shown in one.
pub fn corners_over(radii: [f32; 4], around: Color) -> El {
    let edge = Some(0.0);
    let spread = radii.into_iter().fold(0.0, f32::max);
    let hole = el()
        .pin(edge, edge, edge, edge)
        .corners(radii)
        .box_shadow(Shadow {
            x: 0.0,
            y: 0.0,
            blur: 0.0,
            spread,
            color: around,
            inset: false,
        })
        .shadow_outside()
        .occludes(false);
    el().pin(edge, edge, edge, edge)
        .clip_x()
        .clip_y()
        .occludes(false)
        .a11y_hidden()
        .inert()
        .child(hole)
}

/// `ring-1 ring-foreground/10`: the hairline around cards and popups.
pub fn hairline(el: El, foreground: Color) -> El {
    el.box_shadow(Shadow {
        x: 0.0,
        y: 0.0,
        blur: 0.0,
        spread: 1.0,
        color: pct(foreground, 0.1),
        inset: false,
    })
}
