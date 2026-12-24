//! Opening stored HTML, and giving it back.

mod support;

use kisa_composer::{Command, ComposerDoc, MAX_SUBJECT_LENGTH, SubjectDoc, fill_template};
use rune::{InputCause, Key, Mods};
use support::{fixture, open, press, string, type_text};

#[test]
fn a_document_nobody_edited_gives_back_its_html() {
    for case in fixture(include_str!("fixtures/loaded.json")) {
        let (name, input) = (string(&case["name"]), string(&case["input"]));
        let mut doc = ComposerDoc::new(input);
        let check = |doc: &ComposerDoc| {
            let value = doc.value();
            assert_eq!(value.html, input, "{name}");
            assert_eq!(value.text, string(&case["text"]), "{name}");
            assert_eq!(Some(value.is_empty), case["isEmpty"].as_bool(), "{name}");
        };
        check(&doc);
        // Neither is undoing everything an edit.
        type_text(&mut doc, "x\ny ");
        doc.run(Command::BulletList);
        assert_ne!(doc.value().html, input, "{name}");
        while doc.toolbar().can_undo {
            doc.undo();
        }
        check(&doc);
    }
}

#[test]
fn undo_and_redo_go_through_the_same_messages() {
    for case in fixture(include_str!("fixtures/edited.json")) {
        let name = string(&case["name"]);
        let mut doc = open(
            string(&case["input"]),
            case["variables"].as_bool() == Some(true),
        );
        assert!(support::run(&mut doc, &case["steps"]).is_ok(), "{name}");
        let mut values = vec![doc.value()];
        while doc.toolbar().can_undo {
            doc.undo();
            values.push(doc.value());
        }
        // Taking an input rule back with Backspace leaves one more step to redo.
        while values.len() > 1 {
            values.pop();
            doc.redo();
            assert_eq!(
                values.last().map(|value| &value.html),
                Some(&doc.value().html),
                "{name}"
            );
        }
    }
}

#[test]
fn copied_text_is_what_tiptap_copies() {
    for case in fixture(include_str!("fixtures/copied.json")) {
        let doc = open(string(&case["input"]), false);
        let copied = doc.selected().map(|value| value.text);
        assert_eq!(
            copied.as_deref(),
            case["text"].as_str(),
            "{}",
            case["input"]
        );
    }
}

#[test]
fn copied_html_pastes_as_it_was() {
    for html in [
        "<p>a <strong>**b**</strong></p><ul><li><p>c</p><ul><li><p>d</p></li></ul></li></ul><p>https://e.com</p>",
        "<p>a<br><span class=\"template-variable\" data-template-variable=\"date\">{{date}}</span><img alt=\"a.png\" src=\"cid:1\"></p>",
        "<blockquote><p>a</p><p>b</p></blockquote><pre><code>c\nd</code></pre><p>e</p>",
    ] {
        let mut doc = ComposerDoc::new(html);
        press(&mut doc, Key::Text("a".into()), Mods::CMD);
        let end = doc.edit().text.len();
        doc.edit_mut().set_selection(0, end);
        let Some(copied) = doc.selected() else {
            panic!("nothing is selected")
        };
        let mut other = ComposerDoc::new("");
        other.paste(Some(&copied.html), &copied.text);
        assert_eq!(other.value().html, html);
    }
}

/// `isEmpty` decides whether a message can be sent.
#[test]
fn deleting_everything_leaves_an_empty_message() {
    for html in [
        "<ul><li><p>a</p></li></ul>",
        "<blockquote><p>a</p></blockquote><p>b</p>",
        "<pre><code>a</code></pre>",
    ] {
        for key in [Key::Backspace, Key::Delete] {
            let mut doc = ComposerDoc::new(html);
            let end = doc.edit().text.len();
            doc.edit_mut().set_selection(0, end);
            press(&mut doc, key, Mods::NONE);
            let value = doc.value();
            assert_eq!(
                (value.html.as_str(), value.text.as_str(), value.is_empty),
                ("<p></p>", "", true)
            );
        }
    }
}

#[test]
fn templates_are_sent_with_their_variables_filled_in() {
    let resolve = |text: &str| {
        if text.contains("{{bad}}") {
            Err("Unknown variable")
        } else {
            Ok(text.replace("{{name}}", "<Ann>").replace("{{none}}", ""))
        }
    };
    let variable =
        |name: &str| format!("<span data-template-variable=\"{name}\">{{{{{name}}}}}</span>");
    let filled = |html: &str| fill_template(html, resolve).map(|value| (value.html, value.text));
    assert_eq!(
        filled(&format!("<p>Hi <strong>{}</strong>{}, {{{{name}}}}</p><ul><li>{}</li></ul>", variable("name"), variable("none"), variable("name"))),
        Ok((
            "<p>Hi <strong>&lt;Ann&gt;</strong>, &lt;Ann&gt;</p><ul><li><p>&lt;Ann&gt;</p></li></ul><p></p>".into(),
            "Hi <Ann>, <Ann>\n\n\n\n\n\n<Ann>\n\n".into(),
        ))
    );
    assert_eq!(
        filled(&format!("<blockquote>{}</blockquote>", variable("bad"))),
        Err("Unknown variable")
    );
    assert_eq!(filled("<pre>{{bad}}</pre>"), Err("Unknown variable"));
}

#[test]
fn a_debug_print_shows_no_content() {
    let doc = ComposerDoc::new("<p>secret</p>");
    assert!(!format!("{doc:?}{:?}", doc.value()).contains("secret"));
}

#[test]
fn a_subject_stays_one_line_that_a_header_can_hold() {
    let mut subject = SubjectDoc::new("On {{date}}");
    subject.paste("\r\nat\n{{time}}");
    assert_eq!(subject.text(), "On {{date}} at {{time}}");
    assert_eq!(subject.edit().pills().count(), 2);

    let mut subject = SubjectDoc::new(&"a".repeat(MAX_SUBJECT_LENGTH - 3));
    subject.paste("\u{1f600}\u{1f600}");
    assert_eq!(
        subject.text().encode_utf16().count(),
        MAX_SUBJECT_LENGTH - 1
    );
    let full = format!("{}b", subject.text());
    for typed in ["b", "c"] {
        subject.edit_mut().insert(typed);
        subject.edited(Some(InputCause::Typed));
        assert!(subject.text() == full);
    }
}
