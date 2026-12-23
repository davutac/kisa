//! The messages Kisa builds, against those the Electron app built.

use jiff::tz::TimeZone;
use kisa_contracts::{HtmlAndText, MessageBody};
use kisa_send::outgoing_message::{
    ComposedMessage, OutgoingAddress, OutgoingAttachment, OutgoingMessage, QuotedMessage,
    compose_message, forward_body, forward_subject, is_sendable_address, new_message_id,
    reply_body, reply_subject,
};
use serde::Deserialize;

#[derive(Deserialize)]
struct Fixtures {
    composed: Vec<Composed>,
    quoted: Vec<Quoted>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Composed {
    envelope: Envelope,
    message: Message,
    name: String,
    sent_copy: String,
    transmitted: String,
}

#[derive(Deserialize)]
struct Envelope {
    from: String,
    to: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Message {
    attachments: Vec<Attachment>,
    bcc: Vec<Address>,
    body: Body,
    cc: Vec<Address>,
    date: String,
    from: Address,
    in_reply_to: Option<String>,
    message_id: String,
    #[serde(default)]
    references: Vec<String>,
    subject: String,
    to: Vec<Address>,
}

#[derive(Deserialize)]
struct Address {
    address: String,
    name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Attachment {
    bytes: Vec<u8>,
    content_id: Option<String>,
    filename: String,
    media_type: String,
}

#[derive(Deserialize)]
struct Body {
    html: Option<String>,
    text: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Quoted {
    forward: Body,
    forward_subject: String,
    message: Original,
    reply: Body,
    reply_subject: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Original {
    body: Body,
    cc: Option<String>,
    from: String,
    sent_at: i64,
    subject: String,
    to: Option<String>,
}

fn fixtures() -> Fixtures {
    serde_json::from_str(include_str!("fixtures/messages.json")).expect("the fixtures are valid")
}

fn addresses(addresses: Vec<Address>) -> Vec<OutgoingAddress> {
    addresses
        .into_iter()
        .map(|Address { address, name }| OutgoingAddress { address, name })
        .collect()
}

fn both(body: Body) -> HtmlAndText {
    HtmlAndText {
        html: body.html.unwrap_or_default(),
        text: body.text.unwrap_or_default(),
    }
}

fn compose(mut message: Message) -> ComposedMessage {
    compose_message(&OutgoingMessage {
        attachments: message
            .attachments
            .into_iter()
            .map(|attachment| OutgoingAttachment {
                bytes: attachment.bytes.into(),
                content_id: attachment.content_id,
                filename: attachment.filename,
                media_type: attachment.media_type,
            })
            .collect(),
        bcc: addresses(std::mem::take(&mut message.bcc)),
        body: both(message.body),
        cc: addresses(message.cc),
        date: message.date.parse().expect("a date"),
        from: addresses(vec![message.from]).remove(0),
        in_reply_to: message.in_reply_to,
        message_id: message.message_id,
        references: message.references,
        subject: message.subject,
        to: addresses(message.to),
    })
}

/// The message with the random part of its boundaries replaced, as the fixtures have it.
fn text(bytes: &[u8]) -> String {
    let text = std::str::from_utf8(bytes).expect("a message is text");
    let start = text.find("boundary=\"").expect("a message has parts") + "boundary=\"alt_".len();
    let seed = &text[start..start + 32];

    text.replace(seed, "SEED")
}

#[test]
fn messages_are_byte_for_byte_those_of_the_typescript_app() {
    for case in fixtures().composed {
        let composed = compose(case.message);

        assert_eq!(
            text(&composed.transmitted),
            case.transmitted,
            "{}",
            case.name
        );
        assert_eq!(text(&composed.sent_copy()), case.sent_copy, "{}", case.name);
        assert_eq!(composed.envelope.from, case.envelope.from, "{}", case.name);
        assert_eq!(composed.envelope.to, case.envelope.to, "{}", case.name);
    }
}

#[test]
fn bcc_recipients_get_the_message_and_nobody_learns_of_them() {
    let plain = fixtures().composed.remove(0);
    let composed = compose(plain.message);
    let bcc = "hidden@example.com";

    assert!(composed.envelope.to.iter().any(|to| to == bcc));
    assert!(!text(&composed.transmitted).contains(bcc));
    assert!(text(&composed.sent_copy()).contains("\r\nBcc: hidden@example.com\r\n"));
}

#[test]
fn every_line_stays_short_however_large_the_attachment() {
    let mut message = fixtures().composed.remove(0).message;
    message.subject = "ü".repeat(400);
    message.attachments.push(Attachment {
        bytes: vec![7; 200_000],
        content_id: None,
        filename: "naïve résumé.pdf".to_owned(),
        media_type: "application/pdf".to_owned(),
    });
    let composed = compose(message);

    assert!(
        text(&composed.transmitted)
            .split("\r\n")
            .all(|line| line.len() <= 78)
    );
}

#[test]
fn replies_and_forwards_quote_as_the_typescript_app_does() {
    for case in fixtures().quoted {
        let body = MessageBody {
            html: case.message.body.html,
            text: case.message.body.text,
        };
        let quoted = QuotedMessage {
            body: &body,
            cc: case.message.cc.as_deref(),
            from: &case.message.from,
            sent_at: case.message.sent_at,
            subject: &case.message.subject,
            to: case.message.to.as_deref(),
        };
        let own = HtmlAndText {
            html: "<p>Sure</p>".to_owned(),
            text: "Sure".to_owned(),
        };
        let reply = reply_body(&own, quoted, &TimeZone::UTC);
        let forward = forward_body(&own, quoted, &TimeZone::UTC);

        assert_eq!((reply.html, reply.text), parts(case.reply));
        assert_eq!((forward.html, forward.text), parts(case.forward));
        assert_eq!(reply_subject(&case.message.subject), case.reply_subject);
        assert_eq!(forward_subject(&case.message.subject), case.forward_subject);
    }
}

fn parts(body: Body) -> (String, String) {
    let HtmlAndText { html, text } = both(body);

    (html, text)
}

#[test]
fn an_address_cannot_carry_a_second_header_or_recipient() {
    assert!(is_sendable_address("Zoë.o'neil+tag@bücher.example"));

    for address in [
        "",
        "nobody",
        "@example.com",
        "a@",
        "a@b@c",
        "a@b\r\nBcc: c@d",
        "a@b,c@d",
        "a@b>",
        "a b@c",
        "a@b\0",
    ] {
        assert!(!is_sendable_address(address), "{address:?}");
    }
}

#[test]
fn a_new_message_id_never_repeats_and_never_breaks_its_header() {
    let ids = ["me@example.com", "me@exämple.com", "me@a b"].map(new_message_id);

    assert!(ids[0].ends_with("@example.com"));
    assert!(ids[1].ends_with("@kisa.invalid"));
    assert!(ids[2].ends_with("@kisa.invalid"));
    assert_ne!(new_message_id("me@example.com"), ids[0]);
}
