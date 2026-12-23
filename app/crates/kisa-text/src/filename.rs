//! Names of received attachments.
//!
//! An attachment's name is written by its sender, so it can carry path parts, control characters,
//! or bidirectional overrides that make `invoice<U+202E>fdp.exe` read as `invoiceexe.pdf`. The
//! interface shows the same cleaned name that Save As offers, so what the reader sees is what lands
//! on disk.

use unicode_normalization::UnicodeNormalization;

use crate::{utf16, whitespace};

const MAX_LENGTH: usize = 180;

pub fn sanitize_attachment_filename(filename: &str) -> String {
    // Normalizing first turns a fullwidth solidus into the separator it looks like.
    let normalized: String = filename
        .nfkc()
        .map(|character| if character == '\\' { '/' } else { character })
        .collect();
    let path = normalized.trim_end_matches('/');
    let leaf = path.rsplit('/').next().unwrap_or_default();

    let kept: String = leaf
        .chars()
        .filter(|character| !is_removed(*character))
        .collect();
    // A long gap would push `.exe` out of sight.
    let kept = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = whitespace::trim(&kept).trim_end_matches(['.', ' ']);
    let cleaned = utf16::prefix(trimmed, MAX_LENGTH);
    let usable = if cleaned.is_empty() {
        "attachment"
    } else {
        cleaned
    };

    if is_reserved_on_windows(usable) {
        format!("_{usable}")
    } else {
        usable.to_owned()
    }
}

/// Control characters, what turns the direction of text or cannot be seen, and what Windows refuses
/// in a name. The two joiners stay, which some scripts and emoji are written with.
fn is_removed(character: char) -> bool {
    character.is_control()
        || matches!(
            character,
            '\u{AD}'
                | '\u{61C}'
                | '\u{200B}'
                | '\u{200E}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{FEFF}'
                | '\u{E0000}'..='\u{E007F}'
                | '<'
                | '>'
                | ':'
                | '"'
                | '|'
                | '?'
                | '*'
        )
}

/// `CON`, `COM1` and the like, with or without an extension.
fn is_reserved_on_windows(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();

    match stem.as_bytes() {
        b"aux" | b"con" | b"nul" | b"prn" => true,
        [b'c', b'o', b'm', digit] | [b'l', b'p', b't', digit] => matches!(digit, b'1'..=b'9'),
        _ => false,
    }
}
