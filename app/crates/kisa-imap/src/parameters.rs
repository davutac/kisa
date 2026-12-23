//! MIME parameters in a `BODYSTRUCTURE`, among them the names of attachments.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use kisa_mail::headers::decode_encoded_words;
use kisa_mail::text_decoding::decode_charset;
use regex::Regex;

use crate::wire::Token;

/// `utf-8''na%C3%AFve.pdf`, which some servers report without the `*` that announces it.
static EXTENDED_VALUE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([a-z_0-9-]+)'[a-z]*'([^'\x00-\x08\x0b\x0c\x0e-\x1f\x80-\x{10FFFF}]+)")
        .expect("the pattern for extended values compiles")
});

/// The pieces of one parameter that was cut up or encoded (RFC 2231).
#[derive(Default)]
struct Continuation {
    charset: Option<String>,
    pieces: Vec<(u64, String)>,
}

/// Parameters by name, each with its place in the order they came in.
type Placed = BTreeMap<String, (usize, String)>;

/// Reads `(name value name value …)`. Names become lower case, values are decoded.
pub(crate) fn read_parameters(token: Option<&Token<'_>>) -> BTreeMap<String, String> {
    let items = token.and_then(Token::list).unwrap_or_default();
    let mut parameters = Placed::new();

    for (place, [name, value]) in items.as_chunks().0.iter().enumerate() {
        let name = name.text().unwrap_or_default().to_lowercase();
        let value = decode_encoded_words(&value.text().unwrap_or_default());

        // Given twice, a parameter has its last value.
        parameters.entry(name).or_insert((place, String::new())).1 = value;
    }

    announce_extended_filename(&mut parameters);
    join_continuations(parameters)
}

fn announce_extended_filename(parameters: &mut Placed) {
    let extended = parameters
        .get("filename")
        .and_then(|(_, filename)| EXTENDED_VALUE.captures(filename))
        .filter(|found| is_known_charset(&found[1]))
        .map(|found| format!("{}''{}", &found[1], &found[2]));

    if let Some(extended) = extended {
        let (_, announced) = parameters
            .entry("filename*".into())
            .or_insert((usize::MAX, String::new()));

        if announced.is_empty() {
            *announced = extended;
        }
    }
}

/// Pieces with the same number, which no sender should write, stay in the order they came in.
fn join_continuations(parameters: Placed) -> BTreeMap<String, String> {
    let mut parameters: Vec<_> = parameters.into_iter().collect();
    parameters.sort_by_key(|(_, (place, _))| *place);

    let mut joined = BTreeMap::new();
    let mut continued: BTreeMap<String, Continuation> = BTreeMap::new();

    for (name, (_, value)) in parameters {
        let Some((base, number, is_encoded)) = split_name(&name) else {
            joined.insert(name, value);
            continue;
        };
        let continuation = continued.entry(base.to_owned()).or_default();
        let mut parts = value.splitn(3, '\'');

        let value = match (parts.next(), parts.next(), parts.next()) {
            (Some(charset), Some(_language), Some(encoded)) if number == 0 && is_encoded => {
                let charset = if charset.is_empty() { "utf-8" } else { charset };
                continuation.charset = Some(charset.to_owned());
                encoded.to_owned()
            }
            _ => value,
        };

        continuation.pieces.push((number, value));
    }

    for (name, mut continuation) in continued {
        continuation.pieces.sort_by_key(|(number, _)| *number);
        let value: String = continuation
            .pieces
            .into_iter()
            .map(|(_, piece)| piece)
            .collect();

        joined.insert(
            name,
            match continuation.charset {
                Some(charset) => decode_charset(&undo_percents(&value), Some(&charset)),
                None => decode_encoded_words(&value),
            },
        );
    }

    joined
}

/// Splits `name*`, `name*2` and `name*2*` into the name, the piece's number and whether the piece
/// is encoded. `None` for a name without a star at its end.
fn split_name(name: &str) -> Option<(&str, u64, bool)> {
    let (rest, is_encoded) = match name.strip_suffix('*') {
        Some(rest) => (rest, true),
        None => (name, false),
    };
    let base = rest.trim_end_matches(|character: char| character.is_ascii_digit());
    let digits = &rest[base.len()..];

    match base.strip_suffix('*') {
        Some(base) if !digits.is_empty() => {
            Some((base, digits.parse().unwrap_or(u64::MAX), is_encoded))
        }
        _ if is_encoded => Some((rest, 0, true)),
        _ => None,
    }
}

fn undo_percents(value: &str) -> Vec<u8> {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut at = 0;

    while at < bytes.len() {
        let hex = (bytes[at] == b'%')
            .then(|| bytes.get(at + 1..at + 3))
            .flatten()
            .filter(|digits| digits.iter().all(u8::is_ascii_hexdigit))
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());

        if let Some(byte) = hex {
            decoded.push(byte);
            at += 3;
        } else {
            decoded.push(bytes[at]);
            at += 1;
        }
    }

    decoded
}

/// Whether text before an apostrophe is a charset rather than the start of a plain name such as
/// `rock'n'roll.txt`.
fn is_known_charset(name: &str) -> bool {
    encoding_rs::Encoding::for_label(name.as_bytes()).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::tokens;

    /// The name of an attachment says what opening it does, so none of it may get lost.
    #[test]
    fn a_file_is_shown_under_the_name_its_sender_gave_it() {
        for (parameters, filename) in [
            (r#"("FILENAME" "=?utf-8?q?Caf=C3=A9.pdf?=")"#, "Café.pdf"),
            (r#"("FILENAME*" "iso-8859-1'fr'caf%E9.exe")"#, "café.exe"),
            (r#"("FILENAME" "utf-8''na%C3%AFve.pdf")"#, "naïve.pdf"),
            (
                r#"("FILENAME*2" ".exe" "FILENAME*0*" "utf-8''a%20" "FILENAME*1" "b.pdf")"#,
                "a b.pdf.exe",
            ),
            (r#"("FILENAME" "rock'n'roll.txt")"#, "rock'n'roll.txt"),
        ] {
            let values = tokens(parameters.as_bytes()).expect("the values are read");

            assert_eq!(read_parameters(values.first())["filename"], filename);
        }
    }
}
