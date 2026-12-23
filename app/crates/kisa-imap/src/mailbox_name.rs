//! Mailbox names on the wire: modified UTF-7 (RFC 3501, section 5.1.3), or UTF-8 as it is once
//! `UTF8=ACCEPT` was enabled (RFC 6855).

use std::borrow::Cow;

use base64::Engine as _;
use base64::alphabet::IMAP_MUTF7;
use base64::engine::DecodePaddingMode;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};

const MODIFIED_BASE64: GeneralPurpose = GeneralPurpose::new(
    &IMAP_MUTF7,
    GeneralPurposeConfig::new()
        .with_encode_padding(false)
        .with_decode_padding_mode(DecodePaddingMode::RequireNone)
        .with_decode_allow_trailing_bits(true),
);

/// How this connection writes mailbox names and Gmail labels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum NameEncoding {
    #[default]
    ModifiedUtf7,
    Utf8,
}

impl NameEncoding {
    pub fn encode(self, name: &str) -> Cow<'_, str> {
        match self {
            Self::ModifiedUtf7 => encode(name),
            Self::Utf8 => Cow::Borrowed(name),
        }
    }

    pub fn decode(self, name: &str) -> String {
        match self {
            // What does not decode is a name some program wrote without encoding it.
            Self::ModifiedUtf7 => decode(name).unwrap_or_else(|| name.to_owned()),
            Self::Utf8 => name.to_owned(),
        }
    }
}

fn is_direct(character: char) -> bool {
    matches!(character, ' '..='~')
}

fn encode(name: &str) -> Cow<'_, str> {
    if name
        .chars()
        .all(|character| is_direct(character) && character != '&')
    {
        return Cow::Borrowed(name);
    }

    let mut encoded = String::with_capacity(name.len() * 2);
    let mut shifted = Vec::new();

    for character in name.chars() {
        if is_direct(character) {
            end_shift(&mut encoded, &mut shifted);
            encoded.push(character);
            if character == '&' {
                encoded.push('-');
            }
        } else {
            let mut units = [0; 2];
            for unit in character.encode_utf16(&mut units) {
                shifted.extend(unit.to_be_bytes());
            }
        }
    }

    end_shift(&mut encoded, &mut shifted);
    Cow::Owned(encoded)
}

fn end_shift(encoded: &mut String, shifted: &mut Vec<u8>) {
    if !shifted.is_empty() {
        encoded.push('&');
        MODIFIED_BASE64.encode_string(&shifted, encoded);
        encoded.push('-');
        shifted.clear();
    }
}

fn decode(name: &str) -> Option<String> {
    let mut decoded = String::with_capacity(name.len());
    let mut rest = name;

    while let Some((direct, after)) = rest.split_once('&') {
        decoded.push_str(direct);
        let (shifted, after) = after.split_once('-')?;

        if shifted.is_empty() {
            decoded.push('&');
        } else {
            let bytes = MODIFIED_BASE64.decode(shifted).ok()?;
            let (units, rest) = bytes.as_chunks();
            if !rest.is_empty() {
                return None;
            }
            for character in char::decode_utf16(units.iter().copied().map(u16::from_be_bytes)) {
                decoded.push(character.ok()?);
            }
        }

        rest = after;
    }

    decoded.push_str(rest);
    Some(decoded)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name read one way and written another would name a different mailbox.
    #[test]
    fn names_survive_the_way_to_the_server_and_back() {
        for (name, wire) in [
            ("Archive/2024", "Archive/2024"),
            ("Entwürfe", "Entw&APw-rfe"),
            ("R&D", "R&-D"),
            ("~peter/mail/台北/日本語", "~peter/mail/&U,BTFw-/&ZeVnLIqe-"),
            ("Fun 🎉", "Fun &2DzfiQ-"),
            ("a\r\nb", "a&AA0ACg-b"),
        ] {
            assert_eq!(NameEncoding::ModifiedUtf7.encode(name), wire);
            assert_eq!(NameEncoding::ModifiedUtf7.decode(wire), name);
        }
    }

    #[test]
    fn a_name_that_was_never_encoded_is_kept_as_it_is() {
        for name in ["Sales & Co", "R&D", "&%%-", "&2Dw-", "Entwürfe"] {
            assert_eq!(NameEncoding::ModifiedUtf7.decode(name), name);
        }
        assert_eq!(NameEncoding::Utf8.decode("Entw&APw-rfe"), "Entw&APw-rfe");
        assert_eq!(NameEncoding::Utf8.encode("Entwürfe"), "Entwürfe");
    }
}
