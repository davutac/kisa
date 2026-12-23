//! What a list shows of mail: where a conversation is listed, how its files are named, whether a
//! sender may load images, and a label's colour. Answers are the TypeScript app's.

use kisa_contracts::{LabelBackground, Mailbox, MailboxPlace, PreviewKind};
use kisa_shared::attachment::{
    attachment_preview_kind, attachment_type_label, is_outgoing_inline_image,
};
use kisa_shared::label_color::{label_color, seeded_label_color};
use kisa_shared::places::{ListingFacts, is_discarded, is_listed_in, listing_places, place_key};
use kisa_shared::sender_trust::is_trustworthy_sender;
use serde::Deserialize;

/// A type label is what tells the user that a "CSV" is a program.
#[test]
fn attachments_are_named_and_previewed_as_before() {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Case {
        filename: String,
        is_inline: bool,
        kind: Option<String>,
        label: String,
        media_type: String,
    }

    let cases: Vec<Case> = serde_json::from_str(include_str!("fixtures/attachments.json"))
        .expect("the fixture is valid");

    for case in cases {
        let kind = case.kind.map(|kind| match kind.as_str() {
            "pdf" => PreviewKind::Pdf,
            "image" => PreviewKind::Image,
            other => panic!("no such kind: {other}"),
        });

        assert_eq!(
            attachment_type_label(&case.filename, &case.media_type),
            case.label
        );
        assert_eq!(
            attachment_preview_kind(&case.filename, &case.media_type),
            kind,
            "{} {}",
            case.filename,
            case.media_type
        );
        assert_eq!(is_outgoing_inline_image(&case.media_type), case.is_inline);
    }
}

#[test]
fn trust_needs_an_authenticated_sender_outside_spam() {
    assert!(is_trustworthy_sender(true, ["INBOX"]));
    assert!(!is_trustworthy_sender(false, ["INBOX"]));
    assert!(!is_trustworthy_sender(true, ["INBOX", "SPAM"]));
}

#[test]
fn discarded_mail_is_listed_nowhere_else() {
    let labels = [
        "Work".to_owned(),
        "WORK".to_owned(),
        String::new(),
        "Ärzte".to_owned(),
    ];
    let everywhere = ListingFacts {
        is_in_inbox: true,
        is_in_sent: true,
        is_starred: true,
        user_labels: &labels,
        ..ListingFacts::default()
    };

    assert_eq!(
        listing_places(&everywhere),
        ["inbox", "sent", "starred", "label:work", "label:Ärzte"]
    );

    let trashed = listing_places(&ListingFacts {
        is_in_trash: true,
        ..everywhere
    });
    assert_eq!(trashed, ["trash"]);
    assert!(is_discarded(&trashed));
}

#[test]
fn a_label_named_like_a_mailbox_is_not_that_mailbox() {
    let labels = ["Trash".to_owned()];
    let places = listing_places(&ListingFacts {
        user_labels: &labels,
        ..ListingFacts::default()
    });

    assert!(!is_discarded(&places));
    assert!(!is_listed_in(
        &places,
        &MailboxPlace::System(Mailbox::Trash)
    ));
    assert!(is_listed_in(
        &places,
        &MailboxPlace::Label("tRASH".to_owned())
    ));
    assert_eq!(place_key(&MailboxPlace::Label("ÄB".to_owned())), "label:Äb");
}

/// A label is stored with the colour its name gives, so another colour here would recolour the
/// labels of everyone who switches.
#[test]
fn labels_keep_their_colours() {
    #[derive(Deserialize)]
    struct Fixture {
        seeded: Vec<Seeded>,
        text: Vec<Text>,
    }

    #[derive(Deserialize)]
    struct Seeded {
        background: String,
        name: String,
        text: String,
    }

    #[derive(Deserialize)]
    struct Text {
        background: String,
        text: String,
    }

    let fixture: Fixture = serde_json::from_str(include_str!("fixtures/label-colors.json"))
        .expect("the fixture is valid");

    for Seeded {
        background,
        name,
        text,
    } in fixture.seeded
    {
        let seeded = seeded_label_color(&name);

        assert_eq!(seeded.as_str(), background, "{name}");
        assert_eq!(label_color(&seeded).text, text, "{name}");
    }

    for Text { background, text } in fixture.text {
        let color = LabelBackground::new(background).expect("a colour");

        assert_eq!(label_color(&color).text, text);
    }
}
