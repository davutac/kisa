//! The addresses in a header or an attribution, as Kisa reads them
//! everywhere: `address.ts` in the TypeScript app.

fn is_local_part(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"_.!#$%&'*+/=?^`{|}~-".contains(&byte)
}

/// The length of a domain label at the start of some text: letters, digits
/// and hyphens, ending on neither hyphen, 63 at most.
fn label_len(text: &[u8]) -> Option<usize> {
    if !text.first()?.is_ascii_alphanumeric() {
        return None;
    }

    let run = text
        .iter()
        .take(63)
        .take_while(|byte| byte.is_ascii_alphanumeric() || **byte == b'-')
        .count();

    text[..run]
        .iter()
        .rposition(u8::is_ascii_alphanumeric)
        .map(|last| last + 1)
}

/// A mailbox and the text before it.
pub(crate) struct FoundAddress<'a> {
    pub address: &'a str,
    pub start: usize,
}

/// The first address in some text. A local part only starts where a run of
/// its characters starts: every later position in the same run reaches the
/// same `@`, so trying them all would rescan a long run once per character.
pub(crate) fn first_address(text: &str) -> Option<FoundAddress<'_>> {
    let bytes = text.as_bytes();
    let mut start = 0;

    while start < bytes.len() {
        let run = bytes[start..]
            .iter()
            .take_while(|byte| is_local_part(**byte))
            .count();

        let at = start + run;

        if run == 0 {
            start += 1;
            continue;
        }

        if bytes.get(at) == Some(&b'@')
            && let Some(first) = label_len(&bytes[at + 1..])
        {
            let mut end = at + 1 + first;

            while bytes.get(end) == Some(&b'.')
                && let Some(label) = label_len(&bytes[end + 1..])
            {
                end += 1 + label;
            }

            // Every byte of a match is ASCII, so both ends are character
            // boundaries.
            return Some(FoundAddress {
                address: &text[start..end],
                start,
            });
        }

        start = at + 1;
    }

    None
}

/// The address and name in a `From` header.
pub(crate) struct Mailbox<'a> {
    pub email: &'a str,
    pub name: Option<&'a str>,
}

pub(crate) fn parse_mailbox(header: &str) -> Mailbox<'_> {
    let Some(found) = first_address(header) else {
        return Mailbox {
            email: header,
            name: None,
        };
    };

    let before = crate::js_text::trim(header.split_once('<').map_or("", |(name, _)| name));
    let before = before.strip_prefix('"').unwrap_or(before);
    let name = crate::js_text::trim(before.strip_suffix('"').unwrap_or(before));

    Mailbox {
        email: found.address,
        name: (!name.is_empty()).then_some(name),
    }
}
