//! Drives a document the way the editor element does: a key goes to the document first, then to
//! Rune's edit, whose change goes back to the document.

#![allow(dead_code, reason = "every test binary uses its own part of this")]

use kisa_composer::{Command, ComposerDoc};
use rune::{InputCause, Key, KeyEvent, Mods};
use serde_json::Value;

/// Where the caret or a selection is in the HTML of a fixture.
const FROM: char = '⟦';
const TO: char = '⟧';

/// Opens the document of a fixture. Taking the signs out is an edit like in the recording, but not
/// one that can be undone.
pub fn open(html: &str, has_variables: bool) -> ComposerDoc {
    let mut doc = ComposerDoc::new(html).with_variables(has_variables);
    let (from, to) = (doc.edit().text.find(FROM), doc.edit().text.find(TO));
    for sign in [to, from].into_iter().flatten() {
        doc.edit_mut().set_selection(sign, sign + FROM.len_utf8());
        doc.edit_mut().insert("");
    }
    match (from, to) {
        (Some(from), to) => {
            doc.edited(None);
            doc.edit_mut()
                .set_selection(from, to.map_or(from, |to| to - FROM.len_utf8()));
        }
        // Tiptap's caret goes to the end of what was written.
        (None, _) if doc.edit().text.ends_with('\n') && !html.ends_with("<p></p>") => {
            let end = doc.edit().text.len() - 1;
            doc.edit_mut().set_caret(end);
        }
        _ => {}
    }
    doc.edit_mut().clear_history();
    doc
}

pub fn press(doc: &mut ComposerDoc, key: Key, mods: Mods) {
    let event = KeyEvent { key, mods };
    if doc.key(&event) {
        return;
    }
    let cause = match &event.key {
        Key::Text(_) => InputCause::Typed,
        Key::Enter => InputCause::LineBreak,
        _ => InputCause::Delete,
    };
    doc.edit_mut().key(&event, None);
    doc.edited(Some(cause));
}

pub fn type_text(doc: &mut ComposerDoc, text: &str) {
    for c in text.chars() {
        let key = if c == '\n' {
            Key::Enter
        } else {
            Key::Text(c.to_string())
        };
        press(doc, key, Mods::NONE);
    }
}

/// Runs the steps of a fixture. `Err` names a step this doesn't know.
pub fn run(doc: &mut ComposerDoc, steps: &Value) -> Result<(), String> {
    for step in steps.as_array().into_iter().flatten() {
        let text = |name: &str| step[name].as_str();
        if let Some(typed) = step.as_str() {
            type_text(doc, typed);
        } else if let Some(key) = text("key") {
            let key = match key {
                "Enter" => Key::Enter,
                "Tab" => Key::Tab,
                "Backspace" => Key::Backspace,
                "Delete" => Key::Delete,
                key => return Err(format!("key {key}")),
            };
            let shift = step["shift"].as_bool() == Some(true);
            press(doc, key, if shift { Mods::SHIFT } else { Mods::NONE });
        } else if let Some(name) = text("toggle") {
            doc.run(match name {
                "toggleBold" => Command::Bold,
                "toggleItalic" => Command::Italic,
                "toggleStrike" => Command::Strike,
                "toggleUnderline" => Command::Underline,
                "toggleCode" => Command::Code,
                "toggleBulletList" => Command::BulletList,
                "toggleOrderedList" => Command::NumberedList,
                "toggleBlockquote" => Command::Quote,
                "toggleCodeBlock" => Command::CodeBlock,
                "setHorizontalRule" => Command::Rule,
                name => return Err(format!("command {name}")),
            });
        } else if step.get("link").is_some() {
            match text("link") {
                Some(href) => doc
                    .set_link(href)
                    .map_err(|error| error.message().to_owned())?,
                None => doc.remove_link(),
            }
        } else if let Some(html) = text("paste") {
            doc.paste(Some(html), "");
        } else if let Some(text) = text("pasteText") {
            doc.paste(None, text);
        } else {
            return Err(step.to_string());
        }
    }
    Ok(())
}

pub fn fixture(json: &str) -> Vec<Value> {
    match serde_json::from_str(json) {
        Ok(Value::Array(cases)) => cases,
        other => panic!("not a fixture: {:?}", other.err()),
    }
}

pub fn string(value: &Value) -> &str {
    value
        .as_str()
        .unwrap_or_else(|| panic!("not a string: {value}"))
}
