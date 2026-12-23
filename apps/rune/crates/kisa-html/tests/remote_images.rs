//! That a message shown before the reader allows its images holds no address
//! an image could be fetched from, and that nothing else of it is lost.

use kisa_html::{block_remote_images, contains_remote_images};

fn blocked(html: &str) -> (bool, String) {
    let scan = block_remote_images(html);

    (scan.has_remote_images, scan.html.into_owned())
}

fn assert_blocked(html: &str, expected: &str) {
    assert_eq!(blocked(html), (true, expected.to_owned()));
}

fn assert_kept(html: &str) {
    assert_eq!(blocked(html), (false, html.to_owned()));
}

#[test]
fn strips_remote_image_sources() {
    assert_blocked(
        r#"<p>Hi</p><img alt="Logo" src="https://tracker.example/pixel.gif" width="1">"#,
        r#"<p>Hi</p><img alt="Logo" width="1">"#,
    );
}

#[test]
fn strips_protocol_relative_and_unquoted_sources() {
    assert_blocked(r#"<img src="//cdn.example/a.png">"#, "<img>");
    assert_blocked("<img src=http://cdn.example/a.png>", "<img>");
}

#[test]
fn strips_source_sets_posters_and_background_attributes() {
    assert_blocked(
        concat!(
            r#"<source srcset="https://cdn.example/a.png 1x, https://cdn.example/b.png 2x">"#,
            r#"<video poster="https://cdn.example/poster.jpg"></video>"#,
            r#"<td background="https://cdn.example/tile.png">Cell</td>"#
        ),
        "<source><video></video><td>Cell</td>",
    );
}

#[test]
fn neutralises_remote_urls_in_inline_styles_and_style_blocks() {
    assert_blocked(
        concat!(
            r#"<style>.hero { background-image: url("https://cdn.example/hero.png"); }</style>"#,
            r#"<div style="background: url('https://cdn.example/tile.png') repeat"></div>"#
        ),
        concat!(
            "<style>.hero { background-image: url(about:blank); }</style>",
            r#"<div style="background: url(about:blank) repeat"></div>"#
        ),
    );
}

#[test]
fn keeps_embedded_and_attached_images() {
    assert_kept(concat!(
        r#"<img src="cid:logo@example"><img src="data:image/png;base64,AAAA">"#,
        r#"<div style="background-image: url(data:image/gif;base64,AA)"></div>"#
    ));
}

#[test]
fn leaves_lookalike_attributes_alone() {
    assert_kept(concat!(
        r#"<img data-src="https://cdn.example/a.png" alt="src=https://x.example">"#,
        r#"<a href="https://example.com">Link</a>"#
    ));
}

#[test]
fn does_not_treat_scripts_and_frames_as_images() {
    assert_kept(
        r#"<script src="https://cdn.example/a.js"></script><iframe src="https://cdn.example/a.html"></iframe>"#,
    );
}

#[test]
fn reads_a_raw_less_than_sign_inside_an_attribute_as_part_of_the_tag() {
    assert_blocked(
        r#"<img alt="a<b" src="https://cdn.example/a.png">"#,
        r#"<img alt="a<b">"#,
    );
}

#[test]
fn strips_quoted_style_urls_that_contain_parentheses() {
    assert_blocked(
        r#"<div style="background: url('https://cdn.example/a(1).png')"></div>"#,
        r#"<div style="background: url(about:blank)"></div>"#,
    );
}

#[test]
fn keeps_an_unclosed_trailing_tag_as_written() {
    assert_kept(r#"<p>Hi</p><img src="https://a.example/b"#);
}

#[test]
fn reports_whether_there_is_anything_to_show() {
    assert!(!contains_remote_images(None));
    assert!(!contains_remote_images(Some("<p>No pictures here</p>")));
    assert!(contains_remote_images(Some(
        r#"<img src="https://a.example/b.png">"#
    )));
}

/// Each would take minutes if any part of the scan started over for every
/// `<` or `(` in it.
#[test]
fn scans_runs_of_unfinished_markup_once() {
    for html in [
        "<a".repeat(1_000_000),
        format!("{}>", "<a".repeat(1_000_000)),
        "url(".repeat(1_000_000),
        format!("url({}x", " ".repeat(2_000_000)),
        "<img src=//a ".repeat(200_000),
    ] {
        assert!(!contains_remote_images(Some(&html)));
    }
}
