//! Key caps.

use crate::font;
use crate::look::Look;
use crate::paint::radius;
use crate::theme::pct;
use rune::{Color, El, TextStyle, row, text};

/// The Return arrow comes from another font than the letters, in which it is drawn much smaller
/// than in the one Chromium takes it from.
const ARROWS: [char; 2] = ['↩', '↵'];
const ARROW_SIZE: f32 = 14.0;

fn cap(key: impl Into<String>, fill: Color, ink: Color, corner: f32) -> El {
    let key = key.into();
    let (before, arrow) = match key.find(ARROWS) {
        Some(at) => key.split_at(at),
        None => (key.as_str(), ""),
    };
    let part = |words: &str, size: f32| {
        text(words.to_owned())
            .font(font::medium(font::sized(size, font::leading::NORMAL)))
            .color(ink)
    };
    row()
        .h(20.0)
        .min_w(20.0)
        .px(4.0)
        .radius(corner)
        .items_center()
        .justify_center()
        .fill(fill)
        .children((!before.is_empty()).then(|| part(before, 10.0)))
        .children((!arrow.is_empty()).then(|| part(arrow, ARROW_SIZE)))
}

/// A line of small print that starts with a key, such as "↵ open".
pub fn key_words(look: Look, words: &str, line: TextStyle) -> El {
    let ink = look.theme.muted_foreground;
    let part = |words: &str, font: TextStyle| text(words.to_owned()).font(font).color(ink);
    let Some(rest) = words.strip_prefix(ARROWS) else {
        return part(words, line);
    };
    let arrow = &words[..words.len() - rest.len()];
    let size = line.size * ARROW_SIZE / 10.0;
    row()
        .items_center()
        .h(line.line_height)
        .child(part(arrow, TextStyle { size, ..line }))
        .child(part(rest, line))
}

/// One key.
pub fn kbd(look: Look, key: impl Into<String>) -> El {
    let theme = look.theme;
    // `rounded-lg` is larger than half the height, so the cap is a pill.
    cap(
        key,
        theme.muted,
        theme.muted_foreground,
        radius::LG.min(10.0),
    )
}

/// A key inside a field, such as the search field's hint.
pub fn kbd_in_field(look: Look, key: impl Into<String>) -> El {
    let ink = look.theme.muted_foreground;
    cap(key, pct(ink, 0.1), ink, radius::SM - 2.0)
}

/// Keys pressed together or one after another.
pub fn kbd_group<K: Into<String>>(look: Look, keys: impl IntoIterator<Item = K>) -> El {
    row()
        .items_center()
        .gap(2.0)
        .children(keys.into_iter().map(|key| kbd(look, key)))
}
