//! What a message is after typing, commands and pasting, against what Tiptap gives for the same.

mod support;

use kisa_composer::ComposerValue;
use support::{fixture, open, run, string};

/// Where this editor differs on purpose: the name of the fixture, our HTML, and why.
#[rustfmt::skip]
const DIFFERENT: &[(&str, &str, &str)] = &[
    ("numbered rule from 1 twice", "<ol><li><p>a</p></li></ol><p>1. b</p><p></p>", "Rune numbers from 1 or on from the list above, so another number stays as typed"),
    ("paste lines into item", "<ul><li><p>ax<br>y</p></li></ul><p></p>", "an item is one paragraph, the next goes on a new line of it"),
    ("paste html into code block", "<pre><code>ax\n\ny</code></pre><p></p>", "all of it goes into the block, as the text it is"),
    ("<ul><li><p>a⟦</p></li></ul> [{\"paste\":\"<p>x</p><p>y</p>\"}]", "<ul><li><p>ax<br>y</p></li></ul><p></p>", "an item is one paragraph, the next goes on a new line of it"),
    ("<p>a⟦b</p> [{\"paste\":\"<pre><code>x\\ny</code></pre>\"}]", "<p>ax<br>yb</p>", "a line break in the code is shown, so it is sent as one"),
    ("<p>⟦</p> [{\"pasteText\":\"**https://a.com** `https://b.com`\"}]", "<p><a target=\"_blank\" rel=\"noopener noreferrer nofollow\" href=\"https://a.com\"><strong>https://a.com</strong></a> <code>https://b.com</code></p>", "Tiptap puts the asterisks it removes into the address"),
    ("<ul><li><p>a⟦b</p></li></ul> [{\"pasteText\":\"x\\ny\"}]", "<ul><li><p>ax<br>yb</p></li></ul><p></p>", "an item is one paragraph, the next goes on a new line of it"),
    ("<p>⟦</p> [\"3. a\"]", "<p>3. a</p>", "Rune numbers from 1 or on from the list above, so another number stays as typed"),
    ("<p>⟦</p> [\"1. a\\n\\n3. b\"]", "<ol><li><p>a</p></li></ol><p>3. b</p><p></p>", "Rune numbers from 1 or on from the list above, so another number stays as typed"),
    ("<blockquote><p>⟦</p></blockquote> [\"- a\"]", "<blockquote><p>- a</p></blockquote><p></p>", "quotes hold paragraphs, so a list isn't started in one"),
    ("<p>⟦</p> [\"```ts x\"]", "<pre><code>x</code></pre><p></p>", "the editor has no language to show"),
    ("<pre><code>a\nb⟦</code></pre> [{\"toggle\":\"toggleBulletList\"}]", "<ul><li><p>a<br>b</p></li></ul><p></p>", "a line break in the code is shown, so it is sent as one"),
    ("<ul><li><p>a⟦</p></li></ul> [{\"paste\":\"<blockquote><p>x</p><p>y</p></blockquote>\"}]", "<ul><li><p>ax<br>y</p></li></ul><p></p>", "an item is one paragraph, the next goes on a new line of it"),
    ("<p>⟦a</p><ul><li><p>b</p></li></ul> [\"- \"]", "<ul><li><p>a</p></li><li><p>b</p></li></ul><p></p>", "lists that touch look like one and become one"),
];

#[test]
fn edits_give_what_tiptap_gives() {
    let mut seen = 0;
    for case in fixture(include_str!("fixtures/edited.json")) {
        let name = string(&case["name"]);
        let mut doc = open(
            string(&case["input"]),
            case["variables"].as_bool() == Some(true),
        );
        if let Err(step) = run(&mut doc, &case["steps"]) {
            panic!("{name}: unknown step {step}");
        }
        let value = doc.value();
        if let Some((_, html, _)) = DIFFERENT.iter().find(|(other, ..)| *other == name) {
            seen += 1;
            assert_eq!(
                value,
                ComposerValue::from_html(html),
                "{name}\n{}",
                value.html
            );
            continue;
        }
        assert_eq!(value.html, string(&case["html"]), "{name}");
        assert_eq!(value.text, string(&case["text"]), "{name}");
        assert_eq!(Some(value.is_empty), case["isEmpty"].as_bool(), "{name}");
    }
    assert_eq!(seen, DIFFERENT.len());
}
