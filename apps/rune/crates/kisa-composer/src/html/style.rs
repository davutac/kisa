//! The few inline styles that mean a mark: `font-weight`, `font-style`, `text-decoration`, and
//! `white-space` for how to read the spaces.

use super::dom::Element;
use crate::tree::{MarkKind, Marks};

/// One element's `style` attribute as name and value, later declarations winning.
pub(super) struct Style(Vec<(String, String)>);

impl Style {
    pub fn of(element: &Element) -> Self {
        let mut declarations: Vec<(String, String)> = Vec::new();
        for declaration in split_declarations(element.attribute("style").unwrap_or_default()) {
            let Some((name, value)) = declaration.split_once(':') else {
                continue;
            };
            let name = name.trim().to_ascii_lowercase();
            let value = value.trim().to_ascii_lowercase();
            let value = value.trim_end_matches("!important").trim_end().to_owned();
            if value.is_empty() {
                continue;
            }
            if name == "font" {
                // The shorthand sets what it leaves out back to normal.
                let (weight, slant) = read_font(&value);
                declarations.push(("font-weight".into(), weight));
                declarations.push(("font-style".into(), slant));
            } else {
                declarations.push((name, value));
            }
        }
        Self(declarations)
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .rev()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn keeps_spaces(&self) -> bool {
        self.get("white-space")
            .is_some_and(|value| value.contains("pre"))
    }

    pub fn apply(&self, mut marks: Marks) -> Marks {
        if let Some(weight) = self.get("font-weight") {
            if weight == "400" {
                marks.bold = false;
            } else if is_bold(weight) {
                marks = marks.with(MarkKind::Bold);
            }
        }
        match self.get("font-style") {
            Some("normal") => marks.italic = false,
            Some("italic") => marks = marks.with(MarkKind::Italic),
            _ => {}
        }
        if let Some(line) = self.get("text-decoration") {
            if line.contains("line-through") {
                marks = marks.with(MarkKind::Strike);
            }
            if line.contains("underline") {
                marks = marks.with(MarkKind::Underline);
            }
        }
        marks
    }
}

fn is_bold(weight: &str) -> bool {
    let bytes = weight.as_bytes();
    matches!(weight, "bold" | "bolder")
        || (bytes.len() >= 3
            && (b'5'..=b'9').contains(&bytes[0])
            && bytes.iter().all(u8::is_ascii_digit))
}

fn read_font(value: &str) -> (String, String) {
    let (mut weight, mut slant) = ("normal", "normal");
    for word in value.split_ascii_whitespace() {
        match word {
            "italic" => slant = "italic",
            "bold" | "bolder" | "lighter" => weight = word,
            _ if word.len() == 3 && word.bytes().all(|b| b.is_ascii_digit()) => weight = word,
            "normal" | "oblique" | "small-caps" => {}
            _ => break,
        }
    }
    (weight.into(), slant.into())
}

/// Splits at the semicolons that aren't inside quotes or parentheses, as in `url(data:a;b)`.
fn split_declarations(style: &str) -> Vec<&str> {
    let (mut out, mut start, mut depth, mut quote) = (Vec::new(), 0, 0usize, None);
    for (at, c) in style.char_indices() {
        match (quote, c) {
            (Some(open), _) if c == open => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(') => depth += 1,
            (None, ')') => depth = depth.saturating_sub(1),
            (None, ';') if depth == 0 => {
                out.push(&style[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    out.push(&style[start..]);
    out
}
