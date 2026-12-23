//! What typing turns into: Markdown marks and blocks, template variables, and links.
//!
//! The typed character is already in the text when these run, so taking a rule back is one undo.

use std::ops::Range;

use rune::{Block, Mark};

use crate::flat::{Flat, Paragraph};
use crate::flatten::variable_pill;
use crate::link::{ends_word, link_of_word};

pub(crate) struct Done {
    pub flat: Flat,
    pub caret: usize,
    /// The marks of the text typed next.
    pub marks: Vec<Mark>,
}

/// Stands in for every byte of a line break or a chip in the text the rules look at. It is neither
/// a space nor a delimiter, but it ends a word.
const OBJECT: u8 = 1;

/// The text the rules look at. Its bytes are at the same places as in the document.
pub(crate) fn readable(flat: &Flat, range: Range<usize>) -> String {
    let mut bytes = flat.text.as_bytes()[range.clone()].to_vec();
    bytes
        .iter_mut()
        .filter(|byte| **byte == b'\n')
        .for_each(|byte| *byte = OBJECT);
    for mark in &flat.marks {
        let (start, end) = (mark.start.max(range.start), mark.end.min(range.end));
        if matches!(mark.mark, Mark::Pill(_)) && start < end {
            bytes[start - range.start..end - range.start].fill(OBJECT);
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

pub(crate) fn paragraph_at(flat: &Flat, at: usize) -> Option<Paragraph> {
    flat.paragraphs()
        .into_iter()
        .find(|paragraph| paragraph.range.start <= at && at <= paragraph.range.end)
}

/// Runs the rule the text before the caret completes, if there is one.
pub(crate) fn rule(flat: &Flat, caret: usize, marks: &[Mark], has_variables: bool) -> Option<Done> {
    let paragraph = paragraph_at(flat, caret)?;
    let start = paragraph.range.start;
    if paragraph.block == Block::Code || caret == start {
        return None;
    }
    let before = readable(flat, start..caret);
    let typed = before.chars().next_back().map_or(0, char::len_utf8);
    let previous = before[..before.len() - typed]
        .chars()
        .next_back()
        .map_or(0, char::len_utf8);
    if flat.has_inline_code(&(caret - typed - previous..caret)) {
        return None;
    }
    if has_variables && let Some(found) = variable_before(&before) {
        return Some(insert_variable(
            flat,
            start + found.start..start + found.end,
        ));
    }
    for (delimiter, mark) in MARKS {
        if let Some(found) = marked_before(&before, delimiter) {
            return set_mark(
                flat,
                start + found.start..start + found.end,
                delimiter.len(),
                mark,
                marks,
            );
        }
    }
    if paragraph.block == Block::Paragraph {
        block_rule(flat, &paragraph, caret, &before, marks)
    } else {
        None
    }
}

/// Longer delimiters first: `**b**` also ends in what looks like `*b*`.
pub(crate) const MARKS: [(&str, Mark); 6] = [
    ("**", Mark::Bold),
    ("__", Mark::Bold),
    ("`", Mark::Code),
    ("*", Mark::Italic),
    ("_", Mark::Italic),
    ("~~", Mark::Strike),
];

/// The delimited text that ends `before`, delimiters included. It has to follow a space or the
/// start of the paragraph, so `snake_case_name` stays as it is. Inline code can follow anything.
fn marked_before(before: &str, delimiter: &str) -> Option<Range<usize>> {
    let sign = delimiter.chars().next()?;
    let content_end = before.strip_suffix(delimiter)?.len();
    let content_start = before[..content_end].rfind(sign)? + sign.len_utf8();
    let content = &before[content_start..content_end];
    let start = before[..content_start].strip_suffix(delimiter)?.len();
    let before = before[..start].chars().next_back();
    let follows = if sign == '`' {
        before != Some('`')
    } else {
        before.is_none_or(char::is_whitespace)
    };
    let is_blank = sign != '`' && content.chars().all(char::is_whitespace);
    (follows && !content.is_empty() && !is_blank).then_some(start..content_end + delimiter.len())
}

fn set_mark(
    flat: &Flat,
    found: Range<usize>,
    delimiter: usize,
    mark: Mark,
    marks: &[Mark],
) -> Option<Done> {
    if flat.has_inline_code(&found) {
        return None;
    }
    let mut flat = flat.clone();
    let caret = unwrap_delimiters(&mut flat, &found, delimiter, mark.clone());
    let marks = marks
        .iter()
        .filter(|other| **other != mark)
        .cloned()
        .collect();
    Some(Done { flat, caret, marks })
}

/// Replaces the delimiters around a text by a mark on it. Gives the end of the text.
pub(crate) fn unwrap_delimiters(
    flat: &mut Flat,
    found: &Range<usize>,
    delimiter: usize,
    mark: Mark,
) -> usize {
    let nothing = Flat {
        blocks: vec![Block::Paragraph],
        ..Flat::default()
    };
    flat.splice(found.end - delimiter..found.end, &nothing);
    flat.splice(found.start..found.start + delimiter, &nothing);
    let end = found.end - 2 * delimiter;
    if mark == Mark::Code {
        flat.unmark(found.start..end, |mark| !matches!(mark, Mark::Pill(_)));
    }
    flat.mark(found.start..end, mark);
    end
}

fn variable_before(before: &str) -> Option<Range<usize>> {
    let content_end = before.strip_suffix("}}")?.len();
    let content_start = before[..content_end].rfind(['{', '}'])? + 1;
    let content = &before[content_start..content_end];
    (!content.is_empty()
        && !content.as_bytes().contains(&OBJECT)
        && before[..content_start].ends_with("{{"))
    .then(|| content_start - 2..content_end + 2)
}

/// Every variable written out in `text`.
pub(crate) fn variables_in(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    for (close, _) in text.match_indices("}}") {
        let from = out.last().map_or(0, |range: &Range<usize>| range.end);
        if close >= from
            && let Some(found) = variable_before(&text[from..close + 2])
        {
            out.push(from + found.start..from + found.end);
        }
    }
    out
}

fn insert_variable(flat: &Flat, found: Range<usize>) -> Done {
    let mut flat = flat.clone();
    make_variable(&mut flat, found.clone());
    Done {
        flat,
        caret: found.end,
        marks: Vec::new(),
    }
}

/// Makes a chip of a variable that is written out. It loses the marks the text had.
pub(crate) fn make_variable(flat: &mut Flat, found: Range<usize>) {
    let expression = flat.text[found.start + 2..found.end - 2].to_owned();
    flat.unmark(found.clone(), |_| true);
    flat.mark(found, Mark::Pill(variable_pill(&expression)));
}

fn block_rule(
    flat: &Flat,
    paragraph: &Paragraph,
    caret: usize,
    before: &str,
    marks: &[Mark],
) -> Option<Done> {
    let mut flat = flat.clone();
    let line = paragraph.lines.start;
    let start = paragraph.range.start;
    let nothing = Flat {
        blocks: vec![Block::Paragraph],
        ..Flat::default()
    };
    let sign = before.strip_suffix(char::is_whitespace);
    if matches!(before, "---" | "—-") || matches!(sign, Some("___" | "***")) {
        // The text after the caret goes below the rule.
        let below = Flat {
            text: "\n".into(),
            blocks: vec![Block::Rule, Block::Paragraph],
            ..Flat::default()
        };
        flat.splice(start..caret, &below);
        flat.set_block(line..line + 1, Block::Rule);
        return Some(Done {
            flat,
            caret: start + 1,
            marks: marks.to_vec(),
        });
    }
    let sign = sign?;
    let block = match sign.trim_start() {
        "-" | "+" | "*" => Block::Bullet(0),
        ">" => Block::Quote,
        // Rune numbers a list from 1 or on from the list above. Any other number stays as it was
        // typed, because the reader would get a different one.
        _ if sign
            .strip_suffix('.')
            .and_then(|number| number.parse().ok())
            == Some(numbers_above(&flat, line) + 1) =>
        {
            Block::Numbered(0)
        }
        _ if is_fence(sign) => Block::Code,
        _ => return None,
    };
    flat.splice(start..caret, &nothing);
    flat.set_block(paragraph.lines.clone(), block);
    Some(Done {
        flat,
        caret: start,
        marks: marks.to_vec(),
    })
}

/// Whether a line opens a code block: three backticks or tildes, then maybe a language.
pub(crate) fn is_fence(line: &str) -> bool {
    line.strip_prefix("```")
        .or_else(|| line.strip_prefix("~~~"))
        .is_some_and(|language| language.bytes().all(|b| b.is_ascii_lowercase()))
}

/// How many items the numbered list right above a line has.
fn numbers_above(flat: &Flat, line: usize) -> usize {
    (0..line)
        .rev()
        .take_while(|&at| {
            matches!(flat.blocks[at], Block::Numbered(_)) || flat.blocks[at].list_level() > Some(0)
        })
        .filter(|&at| flat.blocks[at] == Block::Numbered(0) && !flat.is_soft(at))
        .count()
}

/// Links the address before a space that was just typed, and keeps the space itself out of a link
/// it ends. `None` when neither applies.
pub(crate) fn link_before_space(mut flat: Flat, caret: usize) -> Option<Flat> {
    let space = flat.text[..caret]
        .chars()
        .next_back()
        .filter(|&c| c != '\n' && ends_word(c))?;
    let space = caret - space.len_utf8()..caret;
    let mut changed = false;
    if flat.marks.iter().any(|mark| {
        matches!(mark.mark, Mark::Link(_)) && mark.start < space.start && mark.end == caret
    }) {
        flat.unmark(space.clone(), |mark| matches!(mark, Mark::Link(_)));
        changed = true;
    }
    changed |= link_word(&mut flat, space.start);
    changed.then_some(flat)
}

/// Links the last word before `end` if all of it is an address.
pub(crate) fn link_word(flat: &mut Flat, end: usize) -> bool {
    let Some(paragraph) =
        paragraph_at(flat, end).filter(|paragraph| paragraph.block != Block::Code)
    else {
        return false;
    };
    let start = paragraph.range.start;
    let text = readable(flat, start..end);
    let trimmed = text.trim_end_matches(ends_word);
    let word_start = trimmed
        .char_indices()
        .rev()
        .find(|&(_, c)| ends_word(c))
        .map_or(0, |(at, c)| at + c.len_utf8());
    let Some(found) = link_of_word(&trimmed[word_start..]) else {
        return false;
    };
    let at = start + word_start;
    let range = at + found.start..at + found.end;
    if flat.has_inline_code(&range) || flat.has_link(&range) {
        return false;
    }
    flat.mark(range, Mark::Link(found.href));
    true
}
