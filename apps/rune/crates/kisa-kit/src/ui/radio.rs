//! Radio buttons.
//!
//! In Kisa a radio sits in a row beside other controls, so the group is a
//! plain container around whatever the rows are: [`radio_group`] makes it one
//! Tab stop whose arrow keys move the choice, and [`Radio`] is the dot.

use crate::island::still;
use crate::look::Look;
use crate::theme::pct;
use crate::ui::surface::{dimmed, wider_target};
use rune::{El, Tx, col, el, row};

type Change = Box<dyn FnOnce(rune_headless::RadioItem) -> rune_headless::RadioItem>;

/// Wraps rows holding [`Radio`]s. Other controls in the rows need
/// `.focus_group_item(false)`, or the arrow keys would visit them too.
pub fn radio_group(name: impl Into<String>) -> El {
    col()
        .role("radiogroup")
        .label(name)
        .gap(12.0)
        .focus_group()
        .focus_follows()
}

pub struct Radio {
    key: String,
    name: String,
    checked: bool,
    disabled: bool,
    change: Option<Change>,
}

impl Radio {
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

    pub fn on_select<S: 'static>(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.change = Some(Box::new(move |item| item.on_select_tx(f)));
        self
    }

    pub fn build(self, look: Look) -> El {
        let theme = look.theme;
        let mut face = row().size(16.0, 16.0).radius(8.0).center();
        if self.checked {
            face = face.fill(theme.primary).child(still(
                el().size(8.0, 8.0)
                    .radius(4.0)
                    .fill(theme.primary_foreground),
            ));
        } else {
            face = face.fill(pct(theme.input, theme.pick(0.5, 0.8)));
        }
        let face = dimmed(look, face.child(wider_target()), self.disabled);
        let mut item = rune_headless::RadioItem::new(self.key.clone(), self.name)
            .checked(self.checked)
            .disabled(self.disabled)
            .visual(face.key(self.key));
        if let Some(change) = self.change {
            item = change(item);
        }
        item.build()
    }
}
