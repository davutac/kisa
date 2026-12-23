//! How popups and dialogs appear and leave: opacity and scale .95 to 1 in
//! 100 ms. Menus, submenus and the command list have no motion and need none
//! of this; mount them bare.

use crate::island::{island, presence, still};
use crate::look::Look;
use crate::motion::secs;
use rune::{Align, Color, El, Side, Transition, Vec2, col, el};

/// The point a popup grows from: the middle, or the aligned corner, of the
/// edge that faces its anchor (`--transform-origin`).
pub fn popup_origin(side: Side, align: Align) -> Vec2 {
    let along = match align {
        Align::Start => 0.0,
        Align::Center => 0.5,
        Align::End => 1.0,
    };
    match side {
        Side::Bottom => Vec2::new(along, 0.0),
        Side::Top => Vec2::new(along, 1.0),
        Side::Right => Vec2::new(0.0, along),
        Side::Left => Vec2::new(1.0, along),
    }
}

/// The moving part of a popover, select list, date picker or own tooltip.
/// `panel` is the visible box. Hand the result to `rune_headless` as its
/// content, or anchor it yourself; either way it goes in `window_root`'s
/// overlays.
pub fn popup_shell(look: Look, side: Side, align: Align, panel: El) -> El {
    let curve = look.motion.css_transition(secs::POPUP);
    presence(
        col(),
        Transition::scale_anchor(0.95, popup_origin(side, align)),
        curve,
        panel,
    )
}

/// [`popup_shell`] without its panel, for builders that put the rows in
/// themselves. Pass what goes in through `island::still`.
pub fn popup_frame(look: Look, side: Side, align: Align) -> El {
    let curve = look.motion.css_transition(secs::POPUP);
    col()
        .animated_changes()
        .transition(Transition::scale_anchor(0.95, popup_origin(side, align)))
        .transition_motion(curve, curve)
}

/// For `rune_headless::Dialog::layer_box`. The headless dialog wraps its panel
/// in this window-sized layer and drops both together, so the layer has to
/// carry the motion: on the panel, the exit would be cut. The panel sits in
/// the layer's centre, so scaling the layer scales it about its own.
/// Pass the panel itself through [`dialog_panel`].
pub fn dialog_layer(look: Look) -> El {
    let curve = look.motion.css_transition(secs::POPUP);
    col()
        .center()
        .animated_changes()
        .transition(Transition::scale(0.95))
        .transition_motion(curve, curve)
}

/// A dialog's panel under [`dialog_layer`]: it stands still inside it.
pub fn dialog_panel(panel: El) -> El {
    still(panel)
}

/// For `rune_headless::Dialog::scrim`: `bg-black/80 backdrop-blur-xs`, fading.
pub fn dialog_backdrop(look: Look) -> El {
    let curve = look.motion.css_transition(secs::POPUP);
    island(
        el().fill(Color::BLACK.alpha(0.8))
            .backdrop_blur(4.0)
            .transition(Transition::opacity())
            .transition_motion(curve, curve),
        el(),
    )
}
