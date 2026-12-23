//! What a message looks like where there is no web view: in headless runs, which cannot show one,
//! and on platforms without support.

use rune::{Color, El, col, el};

use crate::view::MIN_HEIGHT;

const LINE: f32 = 22.0;
const PADDING: f32 = 16.0;

/// A height that depends on the document alone, so layouts around a message are repeatable.
pub(crate) fn height(html: &str, width: f32) -> f32 {
    let body = html.find("<body").map_or(html, |start| &html[start..]);
    let per_line = ((width - 4.0 * PADDING) / 7.0).max(10.0);
    let mut lines = 0.0_f32;
    let mut in_tag = false;
    let mut run = 0_u32;

    for c in body.chars() {
        match c {
            '<' => {
                lines += (run as f32 / per_line).ceil();
                run = 0;
                in_tag = true;
            }
            '>' => in_tag = false,
            c if !in_tag && !c.is_whitespace() => run += 1,
            _ => {}
        }
    }

    lines += (run as f32 / per_line).ceil();
    (lines * LINE + 2.0 * PADDING).max(MIN_HEIGHT)
}

/// Grey lines of text on whatever is behind the message.
pub(crate) fn element(height: f32) -> El {
    let ink = Color::srgb_u8(128, 128, 128).alpha(0.25);
    let count = ((height - 2.0 * PADDING) / LINE).floor().max(1.0) as usize;
    let mut lines = col().w_full().h(height).padding(PADDING).gap(LINE - 8.0);

    // Enough to fill any window; a long message does not need an element per line.
    for index in 0..count.min(80) {
        let line = el().h(8.0).radius(4.0).fill(ink);
        // Every fourth line ends a paragraph.
        lines = lines.child(if index % 4 == 3 {
            line.w(180.0)
        } else {
            line.w_full()
        });
    }

    lines
}
