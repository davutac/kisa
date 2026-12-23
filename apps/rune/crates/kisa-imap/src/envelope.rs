//! `ENVELOPE`: the headers a mail list shows, as the server read them.

use jiff::tz::TimeZone;
use kisa_mail::headers::decode_encoded_words;
use kisa_mail::session::{EnvelopeAddress, MessageEnvelope};
use kisa_text::whitespace::trim;

use crate::js_date;
use crate::wire::Token;

pub(crate) fn read_envelope(token: &Token<'_>) -> Option<MessageEnvelope> {
    let fields = token.list()?;
    let field = |index: usize| fields.get(index);
    let text = |index: usize| {
        field(index)
            .and_then(Token::text)
            .filter(|text| !text.is_empty())
    };
    let id = |index: usize| {
        text(index)
            .map(|text| trim(&text).to_owned())
            .filter(|id| !id.is_empty())
    };
    let addresses = |index: usize| field(index).map(read_addresses).unwrap_or_default();

    Some(MessageEnvelope {
        date: text(0).and_then(|date| js_date::parse(&date, &TimeZone::system())),
        subject: text(1).map(|subject| decode_encoded_words(&subject)),
        from: addresses(2),
        sender: addresses(3),
        reply_to: addresses(4),
        to: addresses(5),
        cc: addresses(6),
        bcc: addresses(7),
        in_reply_to: id(8),
        message_id: id(9),
    })
}

fn read_addresses(token: &Token<'_>) -> Vec<EnvelopeAddress> {
    token
        .list()
        .unwrap_or_default()
        .iter()
        .filter_map(read_address)
        .collect()
}

/// `(name route mailbox host)`. Without a host it names a group (RFC 9051, section 7.5.2): that
/// is a name and no address. Joining what is there would invent an address the message never
/// held, such as `undisclosed-recipients@`.
fn read_address(token: &Token<'_>) -> Option<EnvelopeAddress> {
    let fields = token.list()?;
    let field = |index: usize| {
        fields
            .get(index)
            .and_then(Token::text)
            .filter(|text| !text.is_empty())
    };
    let name = field(0).map(|name| read_name(&name));

    let address = match field(3) {
        Some(host) => EnvelopeAddress {
            address: Some(format!("{}@{host}", field(2).unwrap_or_default())),
            name,
        },
        None => EnvelopeAddress {
            address: None,
            name: name.or_else(|| field(2).map(|group| read_name(&group))),
        },
    };

    (address.address.is_some() || address.name.is_some()).then_some(address)
}

fn read_name(name: &str) -> String {
    let decoded = decode_encoded_words(name);
    let unquoted = decoded
        .strip_prefix('"')
        .and_then(|name| name.strip_suffix('"'))
        .filter(|name| !name.is_empty())
        .map(str::to_owned);

    unquoted.unwrap_or(decoded)
}
