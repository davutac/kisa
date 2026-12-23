//! Reading mail addresses out of headers and out of what a user typed.
//!
//! Headers are sender-controlled, so everything here reads its input by position, once.

use std::collections::HashSet;

use crate::whitespace::{is_space, trim, trim_end};

/// The most characters DNS allows in one label.
const MAX_DOMAIN_LABEL: usize = 63;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Mailbox {
    pub address: String,
    pub name: Option<String>,
}

/// Parses `Name <address>`, `"Name" <address>`, or a bare `local@domain`, and nothing else.
pub fn parse_mailbox(value: &str) -> Option<Mailbox> {
    let mailbox = trim(value);

    let Some((prefix, bracketed)) = mailbox.split_once('<') else {
        let has_inner_at = mailbox
            .match_indices('@')
            .any(|(index, _)| index > 0 && index + 1 < mailbox.len());

        return (has_inner_at && !mailbox.contains(|c| is_space(c) || c == '>')).then(|| Mailbox {
            address: mailbox.to_owned(),
            name: None,
        });
    };

    // The address runs from the first `<` to the first `>` after it, which has to end the value.
    let address = trim(bracketed.strip_suffix('>').filter(|a| !a.contains('>'))?);
    let name = parse_display_name(prefix)?;

    (!address.is_empty()).then(|| Mailbox {
        address: address.to_owned(),
        name: (!name.is_empty()).then(|| name.to_owned()),
    })
}

/// Reads the display name of `Name <address>`: an optionally quoted run with no quote inside it.
/// `None` means the name is malformed, not absent.
fn parse_display_name(prefix: &str) -> Option<&str> {
    let name = without_outer_quotes(trim_end(prefix));

    (!name.contains('"')).then(|| trim(name))
}

fn without_outer_quotes(name: &str) -> &str {
    let name = name.strip_prefix('"').unwrap_or(name);

    name.strip_suffix('"').unwrap_or(name)
}

/// How a header's sender is shown: the first address in it with the name written before `<`. A
/// header without an address is shown as it is.
pub fn to_displayed_mailbox(header: &str) -> Mailbox {
    let Some(address) = extract_email_addresses(header).next() else {
        return Mailbox {
            address: header.to_owned(),
            name: None,
        };
    };

    let raw_name = header
        .split_once('<')
        .map_or("", |(before, _)| trim(before));
    let name = trim(without_outer_quotes(raw_name));

    Mailbox {
        address: address.to_owned(),
        name: (!name.is_empty()).then(|| name.to_owned()),
    }
}

/// Every address in a header, in order.
///
/// A local part only starts where a run of local-part characters starts. Every later position in
/// the same run reaches the same `@`, so trying them all would reread a long run once per character.
pub fn extract_email_addresses(header: &str) -> impl Iterator<Item = &str> {
    let bytes = header.as_bytes();
    let mut position = 0;

    // Every character of an address is ASCII, so these byte offsets are character boundaries.
    std::iter::from_fn(move || {
        while position < bytes.len() {
            let start = position;
            let starts_run = start == 0 || !is_local_part(bytes[start - 1]);

            while position < bytes.len() && is_local_part(bytes[position]) {
                position += 1;
            }

            if position == start {
                position += 1;
                continue;
            }

            if !starts_run || bytes.get(position) != Some(&b'@') {
                continue;
            }

            if let Some(length) = domain_length(&bytes[position + 1..]) {
                position += 1 + length;

                return Some(&header[start..position]);
            }
        }

        None
    })
}

fn is_local_part(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"_.!#$%&'*+/=?^`{|}~-".contains(&byte)
}

/// The length of the longest domain `bytes` starts with: labels of letters, digits and inner
/// hyphens, joined by dots.
fn domain_length(bytes: &[u8]) -> Option<usize> {
    let mut length = domain_label_length(bytes)?;

    while bytes.get(length) == Some(&b'.')
        && let Some(label) = domain_label_length(&bytes[length + 1..])
    {
        length += 1 + label;
    }

    Some(length)
}

fn domain_label_length(bytes: &[u8]) -> Option<usize> {
    if !bytes.first()?.is_ascii_alphanumeric() {
        return None;
    }

    let run = bytes
        .iter()
        .take(MAX_DOMAIN_LABEL)
        .take_while(|byte| byte.is_ascii_alphanumeric() || **byte == b'-')
        .count();

    bytes[..run]
        .iter()
        .rposition(|byte| *byte != b'-')
        .map(|last| last + 1)
}

/// Reads a delivery list separated by commas, semicolons or line breaks.
///
/// A delivery shortcut can commit the address and send in one press, so a token that is not exactly
/// one address, bare or in `<>`, empties the whole list. Never extract and silently send to a
/// substring of a mistyped recipient.
pub fn parse_email_address_list(value: &str) -> Vec<&str> {
    value
        .split([',', ';', '\n'])
        .map(trim)
        .filter(|token| !token.is_empty())
        .map(|token| {
            let mut found = extract_email_addresses(token);
            let address = found.next()?;
            let is_whole = token == address
                || token
                    .strip_suffix('>')
                    .and_then(|rest| rest.strip_suffix(address))
                    .is_some_and(|rest| rest.ends_with('<'));

            (is_whole && found.next().is_none()).then_some(address)
        })
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default()
}

/// Appends the addresses that are not in `current` yet, whatever their case.
pub fn merge_unique_email_addresses<'a>(
    current: &[&'a str],
    additions: impl IntoIterator<Item = &'a str>,
) -> Vec<&'a str> {
    let mut merged = current.to_vec();
    merged.extend(unique_addresses(additions, current.iter().copied()));

    merged
}

/// The addresses in their first spelling, in order, without any that match an excluded one.
pub(crate) fn unique_addresses<'a, 'b>(
    addresses: impl IntoIterator<Item = &'a str>,
    excluded: impl IntoIterator<Item = &'b str>,
) -> Vec<&'a str> {
    let mut seen: HashSet<String> = excluded.into_iter().map(str::to_lowercase).collect();

    addresses
        .into_iter()
        .filter(|address| seen.insert(address.to_lowercase()))
        .collect()
}

/// The address headers of one message, as displayed text.
#[derive(Clone, Copy, Debug, Default)]
pub struct AddressHeaders<'a> {
    pub from: &'a str,
    pub reply_to: Option<&'a str>,
    pub to: Option<&'a str>,
    pub cc: Option<&'a str>,
    pub bcc: Option<&'a str>,
}

/// Everyone in a conversation given oldest first. Participants from the newest messages are the
/// most likely reply targets, so they come first.
pub fn thread_email_addresses<'a>(
    messages: &[AddressHeaders<'a>],
    excluded: &[&str],
) -> Vec<&'a str> {
    let addresses = messages.iter().rev().flat_map(|message| {
        [
            message.reply_to,
            Some(message.from),
            message.to,
            message.cc,
            message.bcc,
        ]
        .into_iter()
        .flatten()
        .flat_map(extract_email_addresses)
    });

    unique_addresses(addresses, excluded.iter().copied())
}
