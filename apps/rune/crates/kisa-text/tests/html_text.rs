use std::time::{Duration, Instant};

use kisa_text::html_text::to_index_text;

#[test]
fn drops_tags_and_collapses_whitespace() {
    assert_eq!(
        to_index_text(r#"<div class="x">  Hello   world  </div>"#),
        "Hello world"
    );
}

#[test]
fn keeps_block_boundaries_as_word_breaks() {
    // Without this, the two paragraphs would index as one unsearchable token.
    assert_eq!(
        to_index_text("<p>invoice</p><p>attached</p>"),
        "invoice attached"
    );
    assert_eq!(to_index_text("one<br>two"), "one two");
}

#[test]
fn removes_script_and_style_content_entirely() {
    assert_eq!(
        to_index_text("<style>.a{color:red}</style><p>real</p><script>alert(1)</script>"),
        "real"
    );
}

#[test]
fn strips_comments_including_conditional_wrappers() {
    assert_eq!(to_index_text("<!-- hidden note -->visible"), "visible");
    assert_eq!(
        to_index_text("<!--[if mso]><p>outlook</p><![endif]-->visible"),
        "visible"
    );
}

#[test]
fn decodes_the_entities_that_survive_into_indexed_text() {
    assert_eq!(to_index_text("Ben &amp; Jerry&apos;s"), "Ben & Jerry's");
    assert_eq!(to_index_text("caf&#233; &#x2014; open"), "café — open");
    assert_eq!(to_index_text("a&nbsp;b"), "a b");
}

#[test]
fn decodes_each_entity_only_once() {
    assert_eq!(to_index_text("&#38;lt; &amp;#60;"), "&lt; &#60;");
}

#[test]
fn leaves_unknown_entities_alone_rather_than_mangling_them() {
    assert_eq!(to_index_text("&notarealentity; x"), "&notarealentity; x");
}

#[test]
fn ignores_out_of_range_numeric_entities() {
    assert_eq!(to_index_text("&#0; &#1114112;"), "&#0; &#1114112;");
}

#[test]
fn returns_an_empty_string_for_markup_with_no_text() {
    assert_eq!(to_index_text("<div><span></span></div>"), "");
}

#[test]
fn keeps_the_text_of_unclosed_elements_and_comments() {
    assert_eq!(to_index_text("<p>kept</p><style>.a{}"), "kept .a{}");
    assert_eq!(to_index_text("<p>kept</p><!-- open"), "kept <!-- open");
    assert_eq!(to_index_text("<p>kept</p><img src=x"), "kept <img src=x");
}

#[test]
fn removes_a_style_that_follows_an_unclosed_script() {
    assert_eq!(to_index_text("<script>a<style>b</style><p>c</p>"), "a c");
}

/// Each of these once held the TypeScript app for seconds. At this size a pass that rereads the rest
/// of the text for every opening is far over the bound, and a linear one far under it.
#[test]
fn flattens_hostile_markup_in_linear_time() {
    for (label, html) in [
        ("unclosed comments", "<!--".repeat(131_072)),
        ("unclosed styles", "<style>".repeat(262_144)),
        ("unclosed tags", "<".repeat(262_144)),
        // Removing the comment also removes the last `>`.
        (
            "unclosed tags before a comment",
            format!("{}<!---->", "<".repeat(262_144)),
        ),
        ("unfinished entities", "&#x1".repeat(262_144)),
    ] {
        let start = Instant::now();
        to_index_text(&html);

        assert!(start.elapsed() < Duration::from_secs(2), "{label}");
    }
}
