//! A control with its label, help and error around it.

use crate::font;
use crate::look::Look;
use rune::{El, LiveRegion, col, text};

/// `text-xs/relaxed leading-none font-medium`.
pub fn label(look: Look, label: impl Into<String>) -> El {
    text(label.into())
        .font(font::medium(font::sized(12.0, font::leading::NONE)))
        .color(look.theme.foreground)
}

/// A field's own label, one step looser than [`label`].
pub fn field_label(look: Look, label: impl Into<String>) -> El {
    text(label.into())
        .font(font::medium(font::sized(12.0, font::leading::SNUG)))
        .color(look.theme.foreground)
}

pub fn field_description(look: Look, description: impl Into<String>) -> El {
    text(description.into())
        .font(font::sized(12.0, font::leading::NORMAL))
        .color(look.theme.muted_foreground)
        .wrap()
}

/// Read out as soon as it appears.
pub fn field_error(look: Look, error: impl Into<String>) -> El {
    text(error.into())
        .font(font::XS_RELAXED)
        .color(look.theme.destructive)
        .wrap()
        .role("alert")
        .live_region(LiveRegion::Assertive)
}

/// A label over its control, with help and an error under it. The control
/// carries its own accessible name; the text here is for the eye.
pub struct Field {
    label: Option<String>,
    description: Option<String>,
    error: Option<String>,
    control: El,
}

impl Field {
    pub fn new(control: El) -> Self {
        Self {
            label: None,
            description: None,
            error: None,
            control,
        }
    }

    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn error(mut self, error: Option<impl Into<String>>) -> Self {
        self.error = error.map(Into::into);
        self
    }

    pub fn build(self, look: Look) -> El {
        let mut field = col().w_full().gap(8.0);
        if let Some(label) = self.label {
            field = field.child(field_label(look, label).a11y_hidden());
        }
        field = field.child(self.control);
        if let Some(description) = self.description {
            field = field.child(field_description(look, description));
        }
        if let Some(error) = self.error {
            field = field.child(field_error(look, error));
        }
        field
    }
}

/// Fields under one another.
pub fn field_group() -> El {
    col().w_full().gap(16.0)
}
