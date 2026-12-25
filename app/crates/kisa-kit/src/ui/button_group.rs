//! Buttons joined edge to edge, such as Send and its schedule arrow.

use crate::font;
use crate::look::Look;
use crate::paint::radius;
use crate::ui::ai::{AiLight, AiShape, ai_light};
use crate::ui::button::Button;
use rune::{El, el, row, text};

pub enum Piece {
    Button(Box<Button>),
    /// The hairline between two buttons.
    Separator,
    /// `ButtonGroupText`.
    Text(String),
    /// Anything else, which keeps its own corners.
    Other(El),
}

/// A `role="group"` of joined buttons.
pub struct ButtonGroup {
    name: Option<String>,
    ai: AiLight,
    pieces: Vec<Piece>,
}

impl Default for ButtonGroup {
    fn default() -> Self {
        Self::new()
    }
}

impl ButtonGroup {
    pub const fn new() -> Self {
        Self {
            name: None,
            ai: AiLight::Off,
            pieces: Vec::new(),
        }
    }

    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// The light of AI around the whole group.
    pub const fn ai(mut self, light: AiLight) -> Self {
        self.ai = light;
        self
    }

    pub fn button(mut self, button: Button) -> Self {
        self.pieces.push(Piece::Button(Box::new(button)));
        self
    }

    pub fn separator(mut self) -> Self {
        self.pieces.push(Piece::Separator);
        self
    }

    pub fn text(mut self, text: impl Into<String>) -> Self {
        self.pieces.push(Piece::Text(text.into()));
        self
    }

    pub fn child(mut self, child: El) -> Self {
        self.pieces.push(Piece::Other(child));
        self
    }

    pub fn build(self, look: Look) -> El {
        let theme = look.theme;
        let last = self.pieces.len().saturating_sub(1);
        let mut group = row().role("group").items_stretch();
        if let Some(name) = self.name {
            group = group.label(name);
        }
        if self.ai != AiLight::Off {
            group = group
                .radius(radius::MD)
                .hover_group_pointer()
                .child(ai_light(look, AiShape::Button(radius::MD), self.ai));
        }
        for (at, piece) in self.pieces.into_iter().enumerate() {
            let left = if at == 0 { radius::MD } else { 0.0 };
            let right = if at == last { radius::MD } else { 0.0 };
            let corners = [left, right, right, left];
            group = group.child(match piece {
                Piece::Button(button) if at == 0 => button.corners(corners).build(look),
                Piece::Button(button) => button.corners(corners).joined().build(look),
                Piece::Separator => el().w(1.0).my(1.0).fill(theme.input).role("separator"),
                Piece::Text(label) => row()
                    .corners(corners)
                    .px(11.0)
                    .items_center()
                    .fill(theme.muted)
                    .child(text(label).font(font::medium(font::XS_RELAXED))),
                Piece::Other(child) => child,
            });
        }
        group
    }
}
