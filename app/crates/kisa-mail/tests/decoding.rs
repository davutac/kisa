//! Reading sender-controlled bytes: transfer encodings, charsets, encoded words, header blocks
//! and generic ids.
//!
//! The fixtures hold what the TypeScript app answers, run under Electron's own Node. Subjects,
//! bodies and above all ids already in a user's cache were made by it, so these must not drift:
//! another id for the same message would show the mail twice.

use kisa_mail::dialects::DialectKind;
use kisa_mail::headers::{
    decode_encoded_words, header_value, header_values, parse_header_block, parse_message_ids,
};
use kisa_mail::session::{EnvelopeAddress, FetchedMessage, MessageEnvelope};
use kisa_mail::text_decoding::{decode_charset, decode_text_part, decode_transfer_encoding};
use serde::Deserialize;

fn fixture<T: serde::de::DeserializeOwned>(json: &str) -> Vec<T> {
    let rows: Vec<T> = serde_json::from_str(json).expect("the fixture parses");
    assert!(!rows.is_empty());

    rows
}

/// Bytes a fixture holds as well-formed base64, read without the decoder under test.
fn bytes(base64: &str) -> Vec<u8> {
    const ALPHABET: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bits: String = base64
        .trim_end_matches('=')
        .chars()
        .map(|letter| format!("{:06b}", ALPHABET.find(letter).expect("a base64 letter")))
        .collect();

    bits.as_bytes()
        .as_chunks::<8>()
        .0
        .iter()
        .map(|byte| {
            let byte = std::str::from_utf8(byte).expect("binary digits");

            u8::from_str_radix(byte, 2).expect("a byte")
        })
        .collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Identity {
    message_id: Option<String>,
    in_reply_to: Option<String>,
    date: Option<i64>,
    subject: Option<String>,
    from: Option<String>,
    size: Option<u64>,
    headers: Option<String>,
    expected: (String, String),
}

#[test]
fn generic_ids_are_the_ones_the_cache_already_holds() {
    for row in fixture::<Identity>(include_str!("fixtures/generic-identity.json")) {
        let message = FetchedMessage {
            envelope: Some(MessageEnvelope {
                date: row.date,
                from: row
                    .from
                    .map(|address| EnvelopeAddress {
                        address: Some(address),
                        name: None,
                    })
                    .into_iter()
                    .collect(),
                in_reply_to: row.in_reply_to,
                message_id: row.message_id.clone(),
                subject: row.subject.clone(),
                ..MessageEnvelope::default()
            }),
            headers: row.headers.map(String::into_bytes),
            size: row.size,
            uid: 1,
            ..FetchedMessage::default()
        };
        let identity = DialectKind::Generic.identify(&message).expect("an id");

        assert_eq!(
            (identity.message_id.as_str(), identity.thread_id.as_str()),
            (row.expected.0.as_str(), row.expected.1.as_str()),
            "{:?} {:?}",
            row.message_id,
            row.subject
        );
    }
}

#[test]
fn encoded_words_read_as_before() {
    let written: Vec<(String, String)> = fixture(include_str!("fixtures/encoded-words.json"));
    let random = fixture(include_str!("fixtures/encoded-words-random.json"));

    for (value, expected) in written.into_iter().chain(random) {
        assert_eq!(decode_encoded_words(&value), expected, "{value}");
    }

    assert_eq!(decode_encoded_words("plain subject"), "plain subject");
}

#[derive(Deserialize)]
struct Block {
    block: String,
    headers: Vec<(String, String)>,
    truncated: bool,
}

#[test]
fn header_blocks_read_as_before() {
    for row in fixture::<Block>(include_str!("fixtures/header-blocks.json")) {
        let read = parse_header_block(&bytes(&row.block));
        let headers: Vec<_> = read
            .headers
            .into_iter()
            .map(|header| (header.name, header.value))
            .collect();

        assert_eq!((headers, read.truncated), (row.headers, row.truncated));
    }
}

#[derive(Deserialize)]
struct TextPart {
    bytes: String,
    encoding: Option<String>,
    charset: Option<String>,
    text: String,
}

#[test]
fn text_parts_read_as_before() {
    for row in fixture::<TextPart>(include_str!("fixtures/text-parts.json")) {
        assert_eq!(
            decode_text_part(
                &bytes(&row.bytes),
                row.encoding.as_deref(),
                row.charset.as_deref()
            ),
            row.text,
            "{} {:?} {:?}",
            row.bytes,
            row.encoding,
            row.charset
        );
    }
}

#[test]
fn transfer_encodings_decode_as_before_however_malformed() {
    let rows: Vec<(String, String, String)> =
        fixture(include_str!("fixtures/transfer-encodings.json"));

    for (encoding, encoded, decoded) in rows {
        assert_eq!(
            *decode_transfer_encoding(&bytes(&encoded), Some(&encoding)),
            bytes(&decoded),
            "{encoding} {encoded}"
        );
    }
}

#[test]
fn other_transfer_encodings_pass_through() {
    assert_eq!(
        *decode_transfer_encoding(b"pl=61in", Some("8bit")),
        *b"pl=61in"
    );
    assert_eq!(*decode_transfer_encoding(b"pl=61in", None), *b"pl=61in");
}

#[test]
fn charsets_fall_back_without_mojibake() {
    assert_eq!(decode_charset(b"caf\xe9", Some("ISO-8859-1")), "café");
    assert_eq!(decode_charset(b"\x82\xa0", Some("shift_jis")), "あ");
    assert_eq!(decode_charset("café".as_bytes(), Some("us-ascii")), "café");
    assert_eq!(decode_charset(b"caf\xe9", Some("ascii")), "café");
    assert_eq!(
        decode_charset("ü".as_bytes(), Some("x-unknown-charset")),
        "ü"
    );
    assert_eq!(decode_charset("ü".as_bytes(), Some("\"UTF-8\"")), "ü");
    assert_eq!(decode_charset("ü".as_bytes(), None), "ü");
}

#[test]
fn a_header_block_unfolds_decodes_and_stops_at_the_blank_line() {
    let block = [
        "From: =?UTF-8?Q?J=C3=BCrgen?= <j@example.com>",
        "Subject: a long",
        "\tfolded subject",
        "Received: one",
        "Received: two",
        "not a header line",
        "Bad Name: skipped",
        "",
        "body: not a header",
    ]
    .join("\r\n");
    let headers = parse_header_block(block.as_bytes()).headers;

    assert_eq!(
        header_value(&headers, "from"),
        Some("Jürgen <j@example.com>")
    );
    assert_eq!(
        header_value(&headers, "SUBJECT"),
        Some("a long\tfolded subject")
    );
    assert_eq!(
        header_values(&headers, "received").collect::<Vec<_>>(),
        ["one", "two"]
    );
    assert_eq!(header_value(&headers, "body"), None);
    assert_eq!(headers.len(), 4);
}

#[test]
fn a_header_block_is_capped_and_a_cut_one_vouches_for_no_code() {
    let mut lines: Vec<String> = (0..1200).map(|index| format!("X-{index}: v")).collect();
    let whole = parse_header_block(lines[..1000].join("\n").as_bytes());
    let cut = parse_header_block(lines.join("\n").as_bytes());
    assert_eq!((whole.headers.len(), whole.truncated), (1000, false));
    assert_eq!((cut.headers.len(), cut.truncated), (1000, true));

    // A dropped field could be a second code header, so the one that was read is not unique.
    lines[0] = "OTP-Token: \"123456\"; origin=\"https://example.com\"".into();
    let read = |count: usize| {
        header_value(
            &parse_header_block(lines[..count].join("\n").as_bytes()).headers,
            "otp-token",
        )
        .is_some()
    };
    assert!(read(1000));
    assert!(!read(1200));
}

#[test]
fn message_ids_are_bracketed_or_the_whole_value() {
    assert_eq!(
        parse_message_ids(Some("<root@a> <mid@b>\r\n <last@c>")),
        ["root@a", "mid@b", "last@c"]
    );
    assert_eq!(parse_message_ids(Some("bare@id")), ["bare@id"]);
    assert!(parse_message_ids(Some("two words")).is_empty());
    assert!(parse_message_ids(None).is_empty());
}
