//! Signatures already in people's databases must read back as they were written.

use kisa_contracts::{
    EmailSignature, FreeformSignature, MAX_SIGNATURE_NAME_LENGTH, SignatureLayout,
    SignatureSnapshot,
};
use serde_json::{Value, json};

fn structured() -> Value {
    json!({
        "accentColor": "#2563EB",
        "company": "Kisa",
        "companyUrl": "https://kisa.email/",
        "image": {
            "alt": "Portrait",
            "assetId": "asset-1",
            "contentId": "asset-1@signature.kisa.email",
            "frame": "circle",
            "height": 400,
            "size": "md",
            "width": 400
        },
        "includeOnReplies": false,
        "items": [{ "id": "1", "kind": "email", "label": "", "value": "ann@example.com" }],
        "layout": "stacked",
        "mode": "structured",
        "name": "Ann",
        "note": "",
        "role": "Founder"
    })
}

#[test]
fn a_structured_signature_survives_a_round_trip() {
    let stored = structured();
    let signature = EmailSignature::from_stored_json(&stored.to_string());

    let EmailSignature::Structured(read) = &signature else {
        panic!("read as another mode");
    };
    assert_eq!(read.layout, SignatureLayout::Stacked);
    assert_eq!(
        signature.image_asset_id().expect("an image").as_str(),
        "asset-1"
    );
    assert_eq!(serde_json::to_value(&signature).expect("json"), stored);
}

#[test]
fn a_row_from_before_structured_signatures_reads_as_freeform() {
    let json = r#"{"html":"<p>Best,<br>Ana</p>","text":"Best,\r\nAna"}"#;

    assert_eq!(
        EmailSignature::from_stored_json(json),
        EmailSignature::Freeform(FreeformSignature {
            html: "<p>Best,<br>Ana</p>".into(),
            include_on_replies: true,
            text: "Best,\r\nAna".into(),
        })
    );
}

#[test]
fn an_unreadable_or_oversized_row_reads_as_empty() {
    let mut oversized = structured();
    oversized["name"] = Value::from("x".repeat(MAX_SIGNATURE_NAME_LENGTH + 1));
    let mut unknown = structured();
    unknown["layout"] = Value::from("diagonal");

    for json in [
        oversized.to_string(),
        unknown.to_string(),
        "null".into(),
        "{".into(),
    ] {
        assert_eq!(
            EmailSignature::from_stored_json(&json),
            EmailSignature::default()
        );
    }
}

#[test]
fn a_draft_keeps_the_signature_it_was_written_with() {
    let stored = json!({
        "accountId": "ann@example.com",
        "html": "<p>Ann</p>",
        "imageAssetId": "asset-1",
        "imageContentId": "asset-1@signature.kisa.email",
        "text": "Ann"
    });
    let snapshot: SignatureSnapshot = serde_json::from_value(stored.clone()).expect("a snapshot");
    assert!(snapshot.image().is_some());
    assert_eq!(serde_json::to_value(&snapshot).expect("json"), stored);

    let bare = json!({ "accountId": "ann@example.com", "html": "", "text": "" });
    let snapshot: SignatureSnapshot = serde_json::from_value(bare.clone()).expect("a snapshot");
    assert!(snapshot.image().is_none());
    assert_eq!(serde_json::to_value(&snapshot).expect("json"), bare);
}
