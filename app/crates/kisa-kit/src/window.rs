//! The root of every window.

use crate::font;
use crate::look::Look;
use crate::motion::secs;
use crate::paint::radius;
use crate::theme::pct;
use rune::{Anim, Color, Cx, El, HelpLook, Side, Spring};

/// What a window's view returns. `base` fills the window; `overlays` are the
/// popups, dialogs and toasts over it, in paint order (`rune_headless`
/// builders push them into a `Vec<El>`).
///
/// It sets the page's defaults and stops everything Rune animates unasked:
/// layout, colours, elements appearing and leaving, hovers. The overlays are
/// under the same rule, so mount every overlay here and none beside it.
pub fn window_root<S: 'static>(
    cx: &mut Cx<S>,
    look: Look,
    base: El,
    overlays: impl IntoIterator<Item = El>,
) -> El {
    let theme = look.theme;

    cx.foreground(theme.foreground);
    cx.focus_ring(2.0, 0.0, theme.ring);
    cx.help_look(tooltip_look(look));
    // Kisa decides what runs under reduced motion; see `Motion`.
    cx.reduced_motion(false);

    rune_headless::root(base, overlays)
        .fill(theme.background)
        .instant_changes()
        // `instant_changes` leaves colours on their springs.
        .motion(Spring::NONE)
        .hover_motion_within(Anim::INSTANT, Anim::INSTANT)
}

/// How far a 10-point square with corners of 2, standing on its corner and
/// sunk 2 into the box, sticks out of it.
const ARROW: f32 = 4.25;

/// Kisa's tooltip for `El::help`.
pub fn tooltip_look(look: Look) -> HelpLook {
    let theme = look.theme;
    let fade = if look.motion.off() {
        0.0
    } else {
        f64::from(secs::POPUP)
    };

    HelpLook::system(theme.dark)
        .fill(theme.foreground)
        .ink(theme.background)
        .ring(0.0, Color::TRANSPARENT)
        .shadows([])
        .radius(radius::MD)
        .padding(12.0, 6.0)
        .font(font::XS)
        .max_width(Some(320.0))
        .side(Side::Top)
        // The box stands 4 from its element and the arrow points into that gap.
        .arrow(ARROW)
        .gap(4.0 - ARROW)
        .delay(0.0)
        .fade(fade, fade, 0.95)
        .keycaps(
            pct(theme.background, theme.pick(0.2, 0.1)),
            theme.background,
            font::medium(font::sized(10.0, font::leading::XS)),
            false,
        )
        .keycap_shape(20.0, 4.0, radius::SM, 2.0, 6.0)
}
