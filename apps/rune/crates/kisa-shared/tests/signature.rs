//! Signatures against what the Electron app compiled from the same stored rows. They are sent to
//! other people, so the bytes have to match.

use kisa_contracts::{
    AccountId, ContentId, DraftKind, EmailSignature, HtmlAndText, SignatureImageFrame,
    SignatureImageSize, SignatureItem, SignatureItemKind, SignatureSnapshot, StructuredSignature,
};
use kisa_shared::signature::{
    compile_signature, compile_signature_with_image, copy_signature_for_account,
    describe_signature, is_signature_empty, normalize_signature, normalize_signature_url,
    replace_signature_image_source, should_include_signature, signature_image_size,
    signature_snapshot, stitch_signature, stored_signature,
};
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
struct Fixture {
    sizes: Vec<Size>,
    stored: Vec<Stored>,
    urls: Vec<Url>,
}

#[derive(Deserialize)]
struct Size {
    frame: SignatureImageFrame,
    height: u32,
    shown: Shown,
    size: SignatureImageSize,
    width: u32,
}

#[derive(Deserialize)]
struct Shown {
    height: u32,
    width: u32,
}

#[derive(Deserialize)]
struct Stored {
    compiled: Compiled,
    described: String,
    included: Included,
    json: String,
    name: String,
    normalized: Value,
    previewed: Compiled,
    snapshot: Option<Value>,
}

#[derive(Debug, PartialEq, Deserialize)]
struct Compiled {
    html: String,
    text: String,
}

impl From<HtmlAndText> for Compiled {
    fn from(HtmlAndText { html, text }: HtmlAndText) -> Self {
        Self { html, text }
    }
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Included {
    forward: bool,
    new: bool,
    reply: bool,
    reply_all: bool,
}

#[derive(Deserialize)]
struct Url {
    raw: String,
    url: Option<String>,
}

fn fixture() -> Fixture {
    serde_json::from_str(include_str!("fixtures/signatures.json")).expect("the fixture is valid")
}

fn account() -> AccountId {
    AccountId::try_from("ana@kisa.example".to_owned()).expect("a valid address")
}

#[test]
fn stored_signatures_read_and_compile_as_before() {
    for case in fixture().stored {
        let name = &case.name;
        let signature = stored_signature(&case.json);
        let included = |kind| should_include_signature(&signature, kind);
        let mut snapshot = case.snapshot;

        if let Some(snapshot) = &mut snapshot {
            snapshot["accountId"] = "ana@kisa.example".into();
        }

        assert_eq!(
            serde_json::to_value(&signature).expect("it serializes"),
            case.normalized,
            "{name}"
        );
        assert_eq!(
            Compiled::from(compile_signature(&signature)),
            case.compiled,
            "{name}"
        );
        assert_eq!(
            Compiled::from(compile_signature_with_image(
                &signature,
                "kisa://image?a=1&b='2'"
            )),
            case.previewed,
            "{name}"
        );
        assert_eq!(
            signature_snapshot(&account(), &signature)
                .map(|snapshot| serde_json::to_value(snapshot).expect("it serializes")),
            snapshot,
            "{name}"
        );
        assert_eq!(describe_signature(&signature), case.described, "{name}");
        assert_eq!(
            Included {
                forward: included(DraftKind::Forward),
                new: included(DraftKind::New),
                reply: included(DraftKind::Reply),
                reply_all: included(DraftKind::ReplyAll),
            },
            case.included,
            "{name}"
        );
    }
}

/// The one difference from the TypeScript app is an address that is within the limit as typed and
/// past it once written out, which there made the whole signature unreadable.
#[test]
fn only_web_addresses_become_links() {
    for Url { raw, url } in fixture().urls {
        let expected = url.filter(|url| url.len() <= 500);

        assert_eq!(normalize_signature_url(&raw), expected, "{raw:?}");
    }
}

#[test]
fn a_normalized_signature_can_always_be_stored() {
    let signature = EmailSignature::Structured(StructuredSignature {
        company: "Kisa".to_owned(),
        company_url: Some(format!("kisa.example/{}", "ä".repeat(400))),
        items: vec![SignatureItem {
            id: "1".to_owned(),
            kind: SignatureItemKind::Link,
            label: "Site".to_owned(),
            value: format!("kisa.example/{}", "ä".repeat(400)),
        }],
        ..StructuredSignature::default()
    });
    assert!(signature.validate().is_ok());

    let normalized = normalize_signature(signature);
    let json = serde_json::to_string(&normalized).expect("it serializes");

    assert_eq!(stored_signature(&json), normalized);
    assert!(!is_signature_empty(&normalized));
}

#[test]
fn hostile_fields_stay_text() {
    let compiled = compile_signature(&stored_signature(
        r#"{
            "mode": "structured", "layout": "split", "includeOnReplies": true,
            "name": "<script>alert(1)</script>", "role": "A & B",
            "company": "<img src=x onerror=\"alert(1)\">", "companyUrl": "javascript:alert(1)",
            "note": "Line 1\n<b>Line 2</b>",
            "image": {
                "alt": "\" onload=\"alert(1)", "assetId": "a", "contentId": "a@kisa.example",
                "frame": "circle", "size": "md", "width": 56, "height": 56,
                "href": "javascript:alert(2)"
            },
            "items": [
                {"id": "1", "kind": "link", "label": "<b>Click</b>", "value": "javascript:alert(3)"},
                {"id": "2", "kind": "link", "label": "<Script>", "value": "https://kisa.example/?a=1&b=2"}
            ]
        }"#,
    ));

    for unsafe_text in [
        "javascript:",
        "<script",
        "<img src=x",
        "<b>",
        "\" onload=\"",
        "background",
    ] {
        assert!(!compiled.html.contains(unsafe_text), "{unsafe_text}");
    }

    for escaped in [
        "&lt;script&gt;alert(1)&lt;/script&gt;",
        "&lt;img src=x onerror=&quot;alert(1)&quot;&gt;",
        "Line 1<br>&lt;b&gt;Line 2&lt;/b&gt;",
        "&lt;Script&gt;",
        "A &amp; B",
    ] {
        assert!(compiled.html.contains(escaped), "{escaped}");
    }
}

#[test]
fn a_copy_names_the_new_account() {
    let source = stored_signature(
        r#"{
            "mode": "structured", "layout": "split", "includeOnReplies": true,
            "name": "Ana", "role": "", "company": "", "note": "",
            "items": [
                {"id": "1", "kind": "email", "label": "Ana@kisa.example", "value": "ana@KISA.example"},
                {"id": "2", "kind": "email", "label": "Write", "value": "ana@kisa.example"},
                {"id": "3", "kind": "email", "label": "", "value": "team@kisa.example"},
                {"id": "4", "kind": "text", "label": "", "value": "ana@kisa.example"}
            ]
        }"#,
    );
    let EmailSignature::Structured(copied) =
        copy_signature_for_account(&source, " ana@kisa.example ", "ana@home.example")
    else {
        panic!("the kind of signature stays");
    };
    let rows: Vec<(&str, &str)> = copied
        .items
        .iter()
        .map(|item| (item.label.as_str(), item.value.as_str()))
        .collect();

    assert_eq!(
        rows,
        [
            ("ana@home.example", "ana@home.example"),
            ("Write", "ana@home.example"),
            ("", "team@kisa.example"),
            ("", "ana@kisa.example"),
        ]
    );

    let mut ids: Vec<&str> = copied.items.iter().map(|item| item.id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 4);
    assert!(ids.iter().all(|id| id.len() > 1));
}

#[test]
fn images_show_at_the_same_size() {
    for case in fixture().sizes {
        let (width, height) = signature_image_size(case.width, case.height, case.frame, case.size);

        assert_eq!(
            (width.get(), height.get()),
            (case.shown.width, case.shown.height),
            "{}x{} {:?} {:?}",
            case.width,
            case.height,
            case.frame,
            case.size
        );
    }
}

#[test]
fn a_signature_goes_below_the_body() {
    let body = |html: &str, text: &str| HtmlAndText {
        html: html.to_owned(),
        text: text.to_owned(),
    };
    let signature = SignatureSnapshot {
        account_id: account(),
        html: " <div>Ana</div>\n".to_owned(),
        image_asset_id: None,
        image_content_id: None,
        text: "-- \nAna \n".to_owned(),
    };
    let stitched = |of: HtmlAndText| Compiled::from(stitch_signature(of, Some(&signature)));
    let expected = |html: &str, text: &str| Compiled::from(body(html, text));

    assert_eq!(
        stitched(body("<p>Hi</p> \n", "Hi\n\n")),
        expected("<p>Hi</p><div>Ana</div>", "Hi\n\n-- \nAna")
    );
    assert_eq!(
        stitched(body("", "")),
        expected("<div>Ana</div>", "-- \nAna")
    );

    let blank = SignatureSnapshot {
        html: " ".to_owned(),
        text: "\n".to_owned(),
        ..signature
    };

    for nothing in [None, Some(&blank)] {
        assert_eq!(
            Compiled::from(stitch_signature(body("<p>Hi</p> ", "Hi "), nothing)),
            expected("<p>Hi</p> ", "Hi ")
        );
    }
}

#[test]
fn a_shown_signature_takes_only_its_own_image_from_disk() {
    let content_id = ContentId::try_from("a@kisa.example".to_owned()).expect("a valid id");

    assert_eq!(
        replace_signature_image_source(
            r#"<img src="cid:a@kisa.example"><img src="cid:b@kisa.example">"#,
            &content_id,
            "kisa://a?x=1&y=\"2\""
        ),
        r#"<img src="kisa://a?x=1&amp;y=&quot;2&quot;"><img src="cid:b@kisa.example">"#
    );
}
