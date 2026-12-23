//! What a document is loaded with: the setup script and then its own scripts, as one.

use crate::document::Script;

/// The setup script. It runs before the document's own scripts.
const SETUP: &str = include_str!("scripts/setup.js");

pub(crate) fn source(scripts: &[Script]) -> String {
    let mut source = String::from(SETUP);

    for script in scripts {
        source.push_str(&format!(
            "\nkisaRun({}, {}, function () {{\n{}\n}});",
            literal(script.name),
            script.again_after_load,
            script.body
        ));
    }

    source.push_str("\nkisaReady();");
    source
}

/// `text` as a JavaScript string literal.
pub(crate) fn literal(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');

    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') => {
                out.push_str(&format!("\\u{{{:x}}}", u32::from(c)));
            }
            c => out.push(c),
        }
    }

    out.push('"');
    out
}
