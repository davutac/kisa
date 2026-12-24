//! How a message without HTML is shown: as selectable text the app draws
//! itself, with no web view.

use crate::quoted_messages::BodyContent;

/// The layout of a plain-text message, in points. The space on the right
/// leaves room for the buttons over it. Line breaks and runs of spaces are
/// kept as written; long lines wrap, inside a word where one does not fit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextMessageLayout {
    pub padding_top: f32,
    pub padding_right: f32,
    pub padding_bottom: f32,
    pub padding_left: f32,
    pub font_size: f32,
    pub line_height: f32,
}

pub const TEXT_MESSAGE_LAYOUT: TextMessageLayout = TextMessageLayout {
    padding_top: 16.0,
    padding_right: 48.0,
    padding_bottom: 16.0,
    padding_left: 16.0,
    font_size: 14.0,
    line_height: 22.75,
};

impl BodyContent {
    /// What to show of a message: its HTML, or its text, or the snippet its
    /// list row has when the message has neither.
    #[must_use]
    pub fn of_message(html: Option<&str>, text: Option<&str>, snippet: &str) -> Self {
        html.map_or_else(
            || Self::Text(text.unwrap_or(snippet).to_owned()),
            |html| Self::Html(html.to_owned()),
        )
    }
}
