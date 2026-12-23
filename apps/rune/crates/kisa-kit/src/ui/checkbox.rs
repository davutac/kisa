//! The checkbox.

use crate::icons::lucide::{CHECK, MINUS};
use crate::island::still;
use crate::look::Look;
use crate::theme::pct;
use crate::ui::button::ring_shadow;
use crate::ui::surface::{dimmed, invalid_ring, wider_target};
use rune::{El, Tx, icon, row};

type Change = Box<dyn FnOnce(rune_headless::Checkbox) -> rune_headless::Checkbox>;

pub struct Checkbox {
    key: String,
    name: String,
    checked: bool,
    mixed: bool,
    disabled: bool,
    invalid: bool,
    change: Option<Change>,
}

impl Checkbox {
    /// `name` is read out; a visible label goes beside it, in a
    /// [`field`](crate::ui::field).
    pub fn new(key: impl Into<String>, name: impl Into<String>, checked: bool) -> Self {
        Self {
            key: key.into(),
            name: name.into(),
            checked,
            mixed: false,
            disabled: false,
            invalid: false,
            change: None,
        }
    }

    /// Some of what it stands for is chosen.
    pub fn mixed(mut self, mixed: bool) -> Self {
        self.mixed = mixed;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }

    pub fn on_toggle<S: 'static>(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.change = Some(Box::new(move |control| control.on_toggle_tx(f)));
        self
    }

    pub fn build(self, look: Look) -> El {
        let theme = look.theme;
        let on = self.checked || self.mixed;
        let mut face = row()
            .key(self.key)
            .size(16.0, 16.0)
            .radius(4.0)
            .center()
            .fill(if on {
                theme.primary
            } else {
                pct(theme.input, theme.pick(0.5, 0.8))
            });
        if self.invalid {
            face = face.box_shadow(ring_shadow(2.0, invalid_ring(look)));
        }
        if on {
            let art = if self.mixed { &MINUS } else { &CHECK };
            face = face.child(still(icon(art, 14.0).color(theme.primary_foreground)));
        }
        let face = dimmed(look, face.child(wider_target()), self.disabled);
        let mut control = rune_headless::Checkbox::new(self.checked, face)
            .indeterminate(self.mixed)
            .label(self.name)
            .disabled(self.disabled);
        if let Some(change) = self.change {
            control = change(control);
        }
        control.build()
    }
}
