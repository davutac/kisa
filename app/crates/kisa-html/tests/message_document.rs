//! That the document a message is shown in keeps it from acting, and that
//! only web links leave the app. What WebKit then does with a document is for
//! the live checks of `kisa-webview`.

use std::collections::HashMap;

use kisa_html::{
    ColorScheme, EmailDocumentOptions, MessageColors, MessageDocument, create_email_document,
    external_link, inline_images_argument, neutralize_active_elements,
};

fn document(html: &str, allow_remote_images: bool) -> String {
    create_email_document(
        html,
        EmailDocumentOptions {
            allow_remote_images,
            color_scheme: ColorScheme::Light,
            light_surface: false,
        },
    )
}

fn message(html: &str, allow_remote_images: bool) -> MessageDocument {
    let scheme = ColorScheme::Dark;
    let plan = MessageColors::of(html).plan(scheme, false);

    MessageDocument::message(html, scheme, plan, allow_remote_images)
}

fn policy_of(document: &str) -> &str {
    document
        .split_once(r#"http-equiv="Content-Security-Policy" content=""#)
        .and_then(|(_, rest)| rest.split_once('"'))
        .map_or("", |(policy, _)| policy)
}

#[test]
fn turns_every_spelling_of_a_link_start_tag_into_an_inert_element() {
    assert_eq!(
        neutralize_active_elements(concat!(
            r#"<link rel="dns-prefetch" href="//a.example">"#,
            "<LINK REL=preconnect HREF=https://b.example>",
            "<link\nrel=\"prefetch\" href=\"https://c.example\">",
            "<link/rel=icon/href=https://d.example>",
            "<link>"
        )),
        concat!(
            r#"<param rel="dns-prefetch" href="//a.example">"#,
            "<param REL=preconnect HREF=https://b.example>",
            "<param\nrel=\"prefetch\" href=\"https://c.example\">",
            "<param/rel=icon/href=https://d.example>",
            "<param>"
        )
    );
}

#[test]
fn leaves_a_message_no_nested_frame_to_hide_a_link_element_in() {
    // The nested document's markup is entity-encoded, so no scan of the
    // message finds the link element it would create.
    assert_eq!(
        neutralize_active_elements(concat!(
            r#"<iframe srcdoc="&lt;link rel=dns-prefetch href=//a.example&gt;"></iframe>"#,
            "<IFRAME\tsrc=https://b.example>fallback</IFRAME>",
            "<iframe/src=about:blank>"
        )),
        concat!(
            r#"<param srcdoc="&lt;link rel=dns-prefetch href=//a.example&gt;"></iframe>"#,
            "<param\tsrc=https://b.example>fallback</IFRAME>",
            "<param/src=about:blank>"
        )
    );
}

#[test]
fn leaves_a_message_no_meta_element_to_change_the_documents_rules_with() {
    assert_eq!(
        neutralize_active_elements(concat!(
            r#"<meta name="referrer" content="unsafe-url">"#,
            r#"<META HTTP-EQUIV="refresh" CONTENT="0;url=https://a.example">"#,
            "<meta\nhttp-equiv=\"x-dns-prefetch-control\" content=\"on\">"
        )),
        concat!(
            r#"<param name="referrer" content="unsafe-url">"#,
            r#"<param HTTP-EQUIV="refresh" CONTENT="0;url=https://a.example">"#,
            "<param\nhttp-equiv=\"x-dns-prefetch-control\" content=\"on\">"
        )
    );
}

#[test]
fn renames_a_tag_where_removing_it_would_join_the_rest_into_a_new_one() {
    assert_eq!(
        neutralize_active_elements("<<meta>link rel=dns-prefetch href=//a.example>"),
        "<<param>link rel=dns-prefetch href=//a.example>"
    );
}

#[test]
fn leaves_other_tags_and_text_about_these_elements_alone() {
    let html = concat!(
        r#"<linked-data></linked-data><a href="https://e.example">link</a>"#,
        "<p>&lt;link&gt; and &lt;iframe&gt; are text</p>",
        "<metadata></metadata><iframes></iframes><meter></meter>"
    );

    assert_eq!(neutralize_active_elements(html), html);
}

#[test]
fn never_puts_a_messages_link_meta_or_iframe_element_into_the_document() {
    let document = document(
        concat!(
            r#"<p>Hi</p><link rel="dns-prefetch" href="https://tracker.example">"#,
            r#"<meta name="referrer" content="unsafe-url">"#,
            r#"<iframe srcdoc="&lt;link rel=dns-prefetch href=//tracker.example&gt;"></iframe>"#
        ),
        true,
    );

    let (_, message) = document
        .split_once("<body>")
        .expect("the document has a body");

    assert!(message.contains("<p>Hi</p>"));

    for tag in ["<link", "<meta", "<iframe"] {
        assert!(!message.contains(tag), "{tag}");
    }
}

#[test]
fn declares_its_own_rules_before_any_of_the_message_is_parsed() {
    let document = document(r#"<base target="_self"><p>Hi</p>"#, true);
    let (head, _) = document
        .split_once("<body>")
        .expect("the document has a body");

    assert!(head.contains(r#"<meta name="referrer" content="no-referrer">"#));
    // The first `<base target>` in a document is the one that counts.
    assert!(head.contains(r#"<base target="_blank">"#));
    assert!(head.contains("default-src 'none'"));
}

#[test]
fn lets_images_load_over_https_only_once_the_reader_allows_them() {
    let blocked = document("", false);
    let shown = document("", true);

    assert!(policy_of(&blocked).contains("img-src data: cid:;"));
    assert!(policy_of(&shown).contains("img-src data: cid: https:;"));

    let signature = MessageDocument::signature("", ColorScheme::Light).html;

    for document in [&blocked, &shown, &signature] {
        assert!(policy_of(document).starts_with("default-src 'none';"));
        assert!(!policy_of(document).contains("http:"));
        assert!(!policy_of(document).contains("script-src"));
    }
}

/// A remote image is out of the document itself, not only refused by its
/// policy, and what the view is told to let through is the same answer.
#[test]
fn holds_no_remote_image_until_the_reader_allows_it() {
    let html = r#"<img src="https://tracker.example/pixel.gif"><p style="color:red">Hi</p>"#;

    let blocked = message(html, false);
    let shown = message(html, true);

    assert!(!blocked.html.contains("tracker.example"));
    assert!(!blocked.allows_remote_images);
    assert!(shown.html.contains("tracker.example"));
    assert!(shown.allows_remote_images);

    let signature = MessageDocument::signature(html, ColorScheme::Dark);

    assert!(!signature.allows_remote_images);
}

/// Content ids are the sender's. They reach the script as data.
#[test]
fn hands_a_script_inline_images_as_data() {
    let images = HashMap::from([(
        "a\"}\u{2028}".to_owned(),
        "data:image/png;base64,AA".to_owned(),
    )]);

    let argument: HashMap<String, String> =
        serde_json::from_str(&inline_images_argument(&images)).expect("the argument is JSON");

    assert_eq!(argument, images);
}

#[test]
fn message_content_stays_out_of_debug_output() {
    let debug = format!("{:?}", message("<p>Private words</p>", false));

    assert!(!debug.contains("Private"), "{debug}");
}

#[test]
fn opens_only_web_links_outside_the_app() {
    for url in [
        "https://example.com/page?a=b#c",
        "http://example.com/map",
        "HTTPS://example.com/%20",
    ] {
        assert_eq!(external_link(url), Some(url));
    }

    for url in [
        "",
        "file:///etc/hosts",
        "javascript:alert(1)",
        "data:text/html,<p>x</p>",
        "smb://server/share",
        "vscode://file/etc/hosts",
        "mailto:someone@example.com",
        "index.html#/settings",
        "#top",
        "https://",
        "https:///etc/hosts",
        "https:example.com",
        " https://example.com",
        "https://example.com/a b",
        "https://example.com\\@evil.example",
        "https://example.com/\n",
        "https://exämple.com",
    ] {
        assert_eq!(external_link(url), None, "{url}");
    }
}
