//! That a message's own images go where it points at them, and that neither
//! their names nor their types can write anything else into it.

use std::collections::HashMap;

use kisa_html::{
    InlineImageCandidate, MAX_INLINE_IMAGE_BYTES, fill_inline_images, normalize_content_id,
    select_inline_images, to_image_data_url,
};

fn candidate<'a>(content_id: &'a str, media_type: &'a str, size: u64) -> InlineImageCandidate<'a> {
    InlineImageCandidate {
        content_id: Some(content_id),
        media_type,
        size,
    }
}

#[test]
fn reads_every_spelling_of_a_content_id_as_one() {
    for spelling in ["logo@x.example", " <Logo@X.example> ", "logo%40x.example"] {
        assert_eq!(normalize_content_id(spelling), "logo@x.example");
    }

    // A broken escape is left as it is written, never half decoded.
    assert_eq!(normalize_content_id("a%40b%zz"), "a%40b%zz");
    assert_eq!(normalize_content_id("a%ff"), "a%ff");
}

#[test]
fn picks_the_images_a_body_points_at_within_its_budget() {
    let html = r#"<img src="cid:a"><img src='CID:b'><div style="background:url(cid:c)"></div>
        <img src="cid:d"><img src="cid:e"><img src="cid:f"><img src="cid:g">"#;

    let full = MAX_INLINE_IMAGE_BYTES;

    let attachments = [
        candidate("unused", "image/png", 1),
        candidate("<a>", "image/png", full),
        candidate("a", "image/png", 1),
        candidate("b", "text/html", 1),
        candidate("c", "image/png", full + 1),
        candidate("c", "image/png", full),
        candidate("d", "image/png", full),
        candidate("e", "image/png", full - 1),
        candidate("f", "image/png", 2),
        candidate("g", "image/png", 1),
        InlineImageCandidate {
            content_id: None,
            media_type: "image/png",
            size: 1,
        },
    ];

    assert_eq!(select_inline_images(html, &attachments), [1, 5, 6, 7, 9]);
}

#[test]
fn fills_in_the_images_it_has_and_keeps_the_other_references() {
    let images = HashMap::from([("a@x".to_owned(), "data:image/png;base64,AA".to_owned())]);

    assert_eq!(
        fill_inline_images(
            r#"<img src="cid:A%40x"><i style="background:url(cid:a@x)"></i><img src="cid:b">"#,
            &images
        ),
        r#"<img src="data:image/png;base64,AA"><i style="background:url(data:image/png;base64,AA)"></i><img src="cid:b">"#
    );
}

#[test]
fn makes_a_data_url_of_images_only() {
    assert_eq!(
        to_image_data_url("image/svg+xml", b"<svg/>").as_deref(),
        Some("data:image/svg+xml;base64,PHN2Zy8+")
    );

    for media_type in ["text/html", "image/", "image/png\" onload=\"x", "image/a b"] {
        assert!(to_image_data_url(media_type, b"").is_none(), "{media_type}");
    }
}
