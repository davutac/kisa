//! Icon buttons whose hover colours are not one of the kit's: Delete, which turns red, and the ones on
//! a message's own page.

use kisa_kit::Look;
use kisa_kit::island::still;
use kisa_kit::motion::{press_scale, secs};
use kisa_kit::paint::radius;
use rune::{Color, El, Icon, IntoPressHandler, el, icon, row};

pub struct IconButton {
    pub key: String,
    pub name: String,
    pub art: &'static Icon,
    pub side: f32,
    pub icon: f32,
    pub ink: Color,
    pub hover_ink: Color,
    pub hover_fill: Color,
}

pub fn icon_button<M>(look: Look, button: IconButton, on_press: impl IntoPressHandler<M>) -> El {
    let curve = look.motion.css_transition(secs::DEFAULT);
    let edge = Some(1.0);
    let face = row()
        .key(button.key)
        .size(button.side, button.side)
        .radius(radius::MD)
        .center()
        .hover_group_pointer()
        .child(
            el().pin(edge, edge, edge, edge)
                .radius(radius::MD - 1.0)
                .inert()
                .a11y_hidden()
                .fill(Color::TRANSPARENT)
                .group_fill(button.hover_fill)
                .group_motion(curve, curve),
        )
        .child(still(
            icon(button.art, button.icon)
                .color(button.ink)
                .group_color(button.hover_ink)
                .group_motion(curve, curve),
        ));
    rune_headless::Button::new(press_scale(face, look.motion))
        .label(button.name)
        .on_press(on_press)
        .build()
}
