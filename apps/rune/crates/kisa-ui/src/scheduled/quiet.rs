//! A button that deletes, and is red only under the pointer, so that a row of buttons does not shout.

use kisa_kit::Look;
use kisa_kit::icons;
use kisa_kit::island::still;
use kisa_kit::motion::secs;
use kisa_kit::theme::pct;
use kisa_kit::ui::button::{Button, Variant};
use rune::{Color, Icon, el};

/// How the button rests, and where it turns red.
pub(crate) struct Quiet {
    pub ink: Color,
    pub icon: f32,
    /// How far the red stays inside the button, and its corners.
    pub edge: f32,
    pub radius: f32,
}

pub(crate) fn quiet_destructive(
    look: Look,
    key: String,
    name: String,
    art: &'static Icon,
    quiet: &Quiet,
) -> Button {
    let theme = look.theme;
    let curve = look.motion.css_transition(secs::DEFAULT);
    let edges = Some(quiet.edge);
    let ground = el()
        .inert()
        .a11y_hidden()
        .pin(edges, edges, edges, edges)
        .radius(quiet.radius)
        .fill(Color::TRANSPARENT)
        .group_fill(pct(theme.destructive, theme.pick(0.1, 0.2)))
        .group_motion(curve, curve);
    let icon = icons::stroke(art, quiet.icon, 2.0)
        .color(quiet.ink)
        .group_color(theme.destructive)
        .group_motion(curve, curve);
    // A link has no colours of its own under the pointer.
    Button::new(key)
        .name(name)
        .variant(Variant::Link)
        .child(ground)
        .child(still(icon))
}
