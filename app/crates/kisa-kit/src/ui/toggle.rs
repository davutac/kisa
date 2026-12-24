//! Buttons that keep their pressed state until toggled again.

use crate::look::Look;
use crate::theme::pct;
use crate::ui::button::{Button, Pressed, Size, Variant};
use rune::{El, Icon, Tx, row};

/// Which colours a pressed toggle takes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PressedLook {
    Primary,
    Secondary,
    /// The same as unpressed.
    Same,
}

type Change = Box<dyn FnOnce(rune_headless::Toggle) -> rune_headless::Toggle>;

/// A toggle button, `aria-pressed`. Build its look with the methods of the
/// [`Button`] it wraps ([`Self::face`]).
pub struct Toggle {
    face: Button,
    pressed: bool,
    variant: Variant,
    pressed_look: Option<PressedLook>,
    name: Option<String>,
    disabled: bool,
    focusable_when_disabled: bool,
    change: Option<Change>,
}

impl Toggle {
    pub fn new(key: impl Into<String>, name: impl Into<String>, pressed: bool) -> Self {
        Self {
            face: Button::new(key).size(Size::Icon),
            pressed,
            variant: Variant::Ghost,
            pressed_look: None,
            name: Some(name.into()),
            disabled: false,
            focusable_when_disabled: false,
            change: None,
        }
    }

    pub fn icon(self, art: &'static Icon) -> Self {
        self.face(|face| face.icon(art))
    }

    /// Changes the button underneath: its label, size, icon or ink.
    pub fn face(mut self, change: impl FnOnce(Button) -> Button) -> Self {
        self.face = change(self.face);
        self
    }

    pub fn size(self, size: Size) -> Self {
        self.face(|face| face.size(size))
    }

    pub fn variant(mut self, variant: Variant) -> Self {
        self.variant = variant;
        self
    }

    pub fn pressed_look(mut self, look: PressedLook) -> Self {
        self.pressed_look = Some(look);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Stays in the Tab order while disabled, so its tooltip can say why.
    pub fn focusable_when_disabled(mut self) -> Self {
        self.focusable_when_disabled = true;
        self
    }

    pub fn on_toggle<S: 'static>(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.change = Some(Box::new(move |toggle| toggle.on_toggle_tx(f)));
        self
    }

    pub fn build(self, look: Look) -> El {
        let theme = look.theme;
        let pressed_look = self.pressed_look.unwrap_or(match self.variant {
            Variant::Default | Variant::Outline => PressedLook::Primary,
            _ => PressedLook::Secondary,
        });
        let mut face = self.face.variant(self.variant).disabled(self.disabled);
        face.pressed = match pressed_look {
            PressedLook::Primary => Some(Pressed {
                on: self.pressed,
                fill: theme.primary,
                hover: pct(theme.primary, 0.8),
                ink: theme.primary_foreground,
            }),
            PressedLook::Secondary => Some(Pressed {
                on: self.pressed,
                fill: theme.secondary,
                hover: pct(theme.secondary, 0.8),
                ink: theme.secondary_foreground,
            }),
            PressedLook::Same => None,
        };
        let mut el = face.face(look);
        if !self.disabled {
            el = crate::motion::press_scale(el, look.motion);
        }
        let mut toggle = rune_headless::Toggle::new(self.pressed, el);
        if let Some(name) = self.name {
            toggle = toggle.label(name);
        }
        if self.disabled {
            toggle = if self.focusable_when_disabled {
                toggle.aria_disabled(true)
            } else {
                toggle.disabled(true)
            };
        }
        if let Some(change) = self.change {
            toggle = change(toggle);
        }
        toggle.build()
    }
}

/// Toggles in a row, one Tab stop, arrow keys between them.
pub fn toggle_group(name: impl Into<String>) -> El {
    row()
        .role("group")
        .label(name)
        .items_center()
        .gap(4.0)
        .focus_group()
        .no_focus_follows()
}
