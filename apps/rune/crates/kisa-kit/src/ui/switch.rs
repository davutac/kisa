//! The switch.

use crate::island::still;
use crate::look::Look;
use crate::motion::secs;
use crate::paint::{shadow, shadows};
use crate::theme::pct;
use crate::ui::surface::{dimmed, tint, wider_target};
use rune::{El, Transition, Tx, el, row};

type Change = Box<dyn FnOnce(rune_headless::Switch) -> rune_headless::Switch>;

pub struct Switch {
    key: String,
    name: String,
    checked: bool,
    disabled: bool,
    change: Option<Change>,
}

impl Switch {
    pub fn new(key: impl Into<String>, name: impl Into<String>, checked: bool) -> Self {
        Self {
            key: key.into(),
            name: name.into(),
            checked,
            disabled: false,
            change: None,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_toggle<S: 'static>(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.change = Some(Box::new(move |control| control.on_toggle_tx(f)));
        self
    }

    pub fn build(self, look: Look) -> El {
        let theme = look.theme;
        let curve = look.motion.css_transition(secs::DEFAULT);
        let off = theme.pick(theme.primary_foreground, theme.foreground);
        let thumb = shadows(el().size(14.0, 14.0).radius(7.0).fill(off), shadow::XS)
            .animated_changes()
            .transition(Transition::none())
            .offset(if self.checked { 12.0 } else { 0.0 }, 0.0)
            .offset_motion(curve)
            .child(still(tint(
                look,
                7.0,
                theme.primary_foreground,
                self.checked,
            )));
        let track = row()
            .key(self.key)
            .size(28.0, 18.0)
            .radius(9.0)
            .px(1.0)
            .items_center()
            .fill(pct(theme.input, theme.pick(1.0, 0.8)))
            .child(tint(look, 9.0, theme.primary, self.checked))
            .child(thumb)
            .child(wider_target());
        let mut control =
            rune_headless::Switch::new(self.checked, dimmed(look, track, self.disabled))
                .label(self.name)
                .disabled(self.disabled);
        if let Some(change) = self.change {
            control = change(control);
        }
        control.build()
    }
}
