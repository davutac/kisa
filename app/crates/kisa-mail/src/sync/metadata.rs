//! What the server answered about a message, as the cache keeps it.

use kisa_text::otp::{OTP_TOKEN_HEADER, is_otp_header};
use kisa_text::whitespace;

use crate::dialects::MessageIdentity;
use crate::headers::{header_value, parse_header_block, parse_message_ids};
use crate::session::{
    EnvelopeAddress, FetchFields, FetchedMessage, HeaderFields, ImapMailbox, MessageEnvelope,
};
use crate::store::{DialectKind, LocationChange, MailAddress, MessageLocation, MessageMetadata};

/// `requested` is what the fetch asked of the headers, which tells a message without a code header
/// from one whose code header was not looked at.
pub fn to_message_metadata(
    message: &FetchedMessage,
    identity: MessageIdentity,
    requested: &HeaderFields,
) -> MessageMetadata {
    let none = MessageEnvelope::default();
    let envelope = message.envelope.as_ref().unwrap_or(&none);
    let headers = message
        .headers
        .as_deref()
        .map(|block| parse_header_block(block).headers);
    let first_id = |value: Option<&str>| {
        parse_message_ids(value)
            .first()
            .map(|&first| first.to_owned())
    };
    let asked_for_code = match requested {
        HeaderFields::All => true,
        HeaderFields::Named(names) => names.iter().any(|name| name == OTP_TOKEN_HEADER),
        HeaderFields::None => false,
    };

    MessageMetadata {
        bcc: to_address_list(&envelope.bcc),
        cc: to_address_list(&envelope.cc),
        first_reference: first_id(header_value(
            headers.as_deref().unwrap_or_default(),
            "references",
        )),
        from: to_sender(envelope),
        in_reply_to: first_id(envelope.in_reply_to.as_deref()),
        message_id: identity.message_id,
        received_at: message.internal_date.or(envelope.date).unwrap_or_default(),
        reply_to: to_address_list(&envelope.reply_to).into_iter().next(),
        rfc822_message_id: first_id(envelope.message_id.as_deref()),
        sent_at: envelope.date,
        size: message.size.unwrap_or_default(),
        subject: envelope.subject.clone().unwrap_or_default(),
        thread_id: identity.thread_id,
        to: to_address_list(&envelope.to),
        otp_headers: headers.filter(|_| asked_for_code).map(|mut headers| {
            headers.retain(|header| is_otp_header(&header.name));
            headers
        }),
    }
}

fn trimmed(text: Option<&str>) -> Option<String> {
    text.map(whitespace::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

fn to_address_list(addresses: &[EnvelopeAddress]) -> Vec<String> {
    addresses
        .iter()
        .filter_map(|entry| trimmed(entry.address.as_deref()))
        .collect()
}

fn to_sender(envelope: &MessageEnvelope) -> MailAddress {
    let sender = envelope.from.first().or(envelope.sender.first());

    MailAddress {
        address: sender
            .and_then(|sender| trimmed(sender.address.as_deref()))
            .unwrap_or_default(),
        name: sender.and_then(|sender| trimmed(sender.name.as_deref())),
    }
}

/// `\Recent` belongs to the connection that saw a message first, not to the message: a server
/// reports it to one session and not the next, so keeping it would make every pass look like a
/// change.
fn message_flags(flags: &[String]) -> Vec<String> {
    flags
        .iter()
        .filter(|flag| !flag.eq_ignore_ascii_case("\\Recent"))
        .cloned()
        .collect()
}

pub(super) fn to_location(
    dialect: DialectKind,
    mailbox: &ImapMailbox,
    identity: &MessageIdentity,
    message: &FetchedMessage,
) -> MessageLocation {
    MessageLocation {
        flags: message_flags(&message.flags),
        label_ids: dialect.location_labels(message, mailbox),
        message_id: identity.message_id.clone(),
        modseq: message.modseq,
        uid: message.uid,
    }
}

/// Fresh flags and labels of copies already cached.
pub(super) fn to_location_changes(
    dialect: DialectKind,
    mailbox: &ImapMailbox,
    messages: &[FetchedMessage],
) -> Vec<LocationChange> {
    messages
        .iter()
        .map(|message| LocationChange {
            flags: message_flags(&message.flags),
            label_ids: dialect.location_labels(message, mailbox),
            modseq: message.modseq,
            uid: message.uid,
        })
        .collect()
}

/// Flags, and Gmail's labels, which a server changes without new UIDs.
pub(super) fn change_fields(dialect: DialectKind) -> FetchFields {
    FetchFields {
        flags: true,
        gmail: dialect == DialectKind::Gmail,
        ..FetchFields::default()
    }
}
