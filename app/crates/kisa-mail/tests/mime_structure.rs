//! Which parts of a message are shown as its text. A part planned as neither text nor attachment
//! would be hidden from the reader.

use std::collections::BTreeMap;

use kisa_mail::mime_structure::{
    BodyStructureNode, MessagePart, MimeLimits, plan_message_structure,
};
use kisa_mail::store::MessageStructure;

fn named(name: &str, value: &str) -> BTreeMap<String, String> {
    BTreeMap::from([(name.to_owned(), value.to_owned())])
}

fn leaf(part: &str, mime_type: &str) -> BodyStructureNode {
    BodyStructureNode {
        encoding: Some("quoted-printable".into()),
        parameters: named("charset", "utf-8"),
        part: Some(part.into()),
        size: Some(1000),
        mime_type: mime_type.into(),
        ..BodyStructureNode::default()
    }
}

fn multipart(mime_type: &str, child_nodes: Vec<BodyStructureNode>) -> BodyStructureNode {
    BodyStructureNode {
        child_nodes,
        mime_type: mime_type.into(),
        ..BodyStructureNode::default()
    }
}

fn plan(root: &BodyStructureNode) -> MessageStructure {
    plan_message_structure(root, MimeLimits::default())
}

fn sections(parts: &[MessagePart]) -> Vec<&str> {
    parts.iter().map(|part| part.section.as_str()).collect()
}

#[test]
fn an_alternative_shows_its_html_and_leaves_plain_text_on_the_server() {
    let alternative = BodyStructureNode {
        part: Some("1".into()),
        ..multipart(
            "multipart/alternative",
            vec![leaf("1.1", "text/plain"), leaf("1.2", "text/html")],
        )
    };
    let report = BodyStructureNode {
        disposition: Some("attachment".into()),
        disposition_parameters: named("filename", " report.pdf "),
        encoding: Some("base64".into()),
        size: Some(50_000),
        ..leaf("2", "application/pdf")
    };
    let structure = plan(&multipart("multipart/mixed", vec![alternative, report]));

    assert_eq!(sections(&structure.bodies), ["1.2"]);
    assert_eq!(sections(&structure.attachments), ["2"]);
    assert_eq!(structure.attachments[0].filename, "report.pdf");
    assert_eq!(structure.attachments[0].mime_type, "application/pdf");
    assert_eq!(structure.attachments[0].size, 50_000);
    assert_eq!(structure.root.section, "");
    assert!(!structure.truncated);
}

#[test]
fn plain_text_without_an_html_sibling_is_shown() {
    let structure = plan(&multipart(
        "multipart/alternative",
        vec![leaf("1", "text/plain"), leaf("2", "text/plain")],
    ));

    assert_eq!(sections(&structure.bodies), ["1", "2"]);
}

#[test]
fn a_single_part_message_is_section_one() {
    let structure = plan(&BodyStructureNode {
        part: None,
        ..leaf("", "TEXT/PLAIN")
    });

    assert_eq!(sections(&structure.bodies), ["1"]);
    assert_eq!(structure.bodies[0].mime_type, "text/plain");
}

#[test]
fn inline_images_and_named_text_are_attachments() {
    let logo = BodyStructureNode {
        id: Some("<logo@x>".into()),
        ..leaf("2", "image/png")
    };
    let notes = BodyStructureNode {
        parameters: named("name", "notes.txt"),
        ..leaf("3", "text/plain")
    };
    let structure = plan(&multipart(
        "multipart/related",
        vec![leaf("1", "text/html"), logo, notes],
    ));

    assert_eq!(sections(&structure.bodies), ["1"]);
    assert_eq!(sections(&structure.attachments), ["2", "3"]);
    assert_eq!(
        structure.attachments[0].content_id.as_deref(),
        Some("logo@x")
    );
    assert_eq!(structure.attachments[0].filename, "");
    assert_eq!(structure.attachments[1].filename, "notes.txt");
}

#[test]
fn text_over_the_size_limits_is_offered_as_an_attachment() {
    let sized = |part| BodyStructureNode {
        size: Some(60),
        ..leaf(part, "text/html")
    };
    let structure = plan_message_structure(
        &multipart("multipart/mixed", vec![sized("1"), sized("2")]),
        MimeLimits {
            max_text_bytes: 100,
            max_text_part_bytes: 100,
            ..MimeLimits::default()
        },
    );

    assert_eq!(sections(&structure.bodies), ["1"]);
    assert_eq!(sections(&structure.attachments), ["2"]);
    assert!(structure.truncated);
}

#[test]
fn parts_and_depth_are_limited() {
    let deep = (0..30).fold(leaf("x", "text/plain"), |inner, _| {
        multipart("multipart/mixed", vec![inner])
    });
    assert!(plan(&deep).truncated);

    let images = (1..=20)
        .map(|index| leaf(&index.to_string(), "image/png"))
        .collect();
    let wide = plan_message_structure(
        &multipart("multipart/mixed", images),
        MimeLimits {
            max_parts: 5,
            ..MimeLimits::default()
        },
    );
    assert_eq!(wide.attachments.len(), 4);
    assert!(wide.truncated);
}

#[test]
fn an_attached_message_is_not_descended_into() {
    let forwarded = BodyStructureNode {
        child_nodes: vec![leaf("2", "text/html")],
        ..leaf("2", "message/rfc822")
    };
    let structure = plan(&multipart(
        "multipart/mixed",
        vec![leaf("1", "text/plain"), forwarded],
    ));

    assert_eq!(sections(&structure.bodies), ["1"]);
    assert_eq!(sections(&structure.attachments), ["2"]);
}
