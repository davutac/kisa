//! Finds the earlier messages quoted at the end of a message body, so the
//! conversation can show each as a message of its own. Nothing but `>` marks a
//! quote in a standard way (RFC 3676), so the start of one is recognized by
//! the lines clients write above it.

pub(crate) mod headers;
pub(crate) mod sender;

use headers::{
    MAX_HEADER_FIELDS, MAX_HEADER_LINE_LENGTH, is_forward_separator_line, is_header_field_line,
    is_original_message_line, is_outlook_from_line, is_outlook_rule, is_outlook_sent_line,
    is_own_text, is_quote_header_line, is_quoted, is_wrapped_attribution,
};
use sender::{QuoteSender, parse_quote_sender};

use crate::js_text::{is_blank, is_longer_than, is_space, trim, trim_end, trim_start};

/// Past this many lines a body is shown whole rather than scanned.
const MAX_QUOTE_SCAN_LINES: usize = 5000;

/// How many messages deep a chain of quotes is unpacked.
pub(crate) const MAX_QUOTE_DEPTH: usize = 12;

/// How far below an Outlook "From:" its "Sent:" line may sit.
const OUTLOOK_FIELD_LOOKAHEAD: usize = 4;

struct QuoteHeader {
    /// The first line of the quote, the header or a rule drawn above it.
    start: usize,
    /// The first line after the header.
    end: usize,
}

struct QuoteSpan {
    /// The first line of the quote: its header, or its first quoted line.
    start: usize,
    /// The first line of what the quoted message itself said.
    content_start: usize,
}

fn is_outlook_header_at(lines: &[&str], index: usize) -> bool {
    is_outlook_from_line(lines[index])
        && lines
            .iter()
            .skip(index + 1)
            .take(OUTLOOK_FIELD_LOOKAHEAD)
            .any(|line| is_outlook_sent_line(line))
}

fn previous_non_blank(lines: &[&str], index: usize) -> Option<usize> {
    lines[..index].iter().rposition(|line| !is_blank(line))
}

fn find_first_header(lines: &[&str], from: usize) -> Option<QuoteHeader> {
    for (index, line) in lines.iter().enumerate().skip(from) {
        if !is_own_text(line) {
            continue;
        }

        if is_quote_header_line(line) {
            return Some(QuoteHeader {
                start: index,
                end: index + 1,
            });
        }

        // A client that wraps at 76 characters can split the attribution after
        // the sender's name.
        if lines
            .get(index + 1)
            .is_some_and(|next| is_own_text(next) && is_wrapped_attribution(line, next))
        {
            return Some(QuoteHeader {
                start: index,
                end: index + 2,
            });
        }

        if is_outlook_header_at(lines, index) {
            let rule =
                previous_non_blank(lines, index).filter(|rule| is_outlook_rule(lines[*rule]));

            return Some(QuoteHeader {
                start: rule.unwrap_or(index),
                end: index + 1,
            });
        }
    }

    None
}

fn has_text_before(lines: &[&str], end: usize) -> bool {
    lines[..end].iter().any(|line| is_own_text(line))
}

/// Where a quote under a header ends the body: the header's line, or nothing
/// when the reply carries on between the quoted lines.
fn header_quote_start(lines: &[&str], header: &QuoteHeader) -> Option<usize> {
    let rest = &lines[header.end..];
    let first_line = rest.iter().find(|line| !is_blank(line));

    // Under Outlook's block the original follows as plain text, so everything
    // after the header is quoted. Under an attribution the quote is `>` lines,
    // and an unquoted line among them is the reply answering inline.
    let answers_inline =
        first_line.is_some_and(|line| is_quoted(line)) && rest.iter().any(|line| is_own_text(line));

    (!answers_inline).then_some(header.start)
}

/// A run of `>` lines that ends the body, with no header the patterns know.
/// A short line ending in a colon right above it is taken as its attribution.
fn trailing_quote_span(lines: &[&str]) -> Option<QuoteSpan> {
    let last = previous_non_blank(lines, lines.len()).filter(|last| is_quoted(lines[*last]))?;
    let mut content_start = last;

    for (index, line) in lines[..last].iter().enumerate().rev() {
        if is_quoted(line) {
            content_start = index;
        } else if !is_blank(line) {
            break;
        }
    }

    let attribution = previous_non_blank(lines, content_start).filter(|above| {
        let line = trim(lines[*above]);

        line.ends_with(':') && !is_longer_than(line, MAX_HEADER_LINE_LENGTH)
    });

    Some(QuoteSpan {
        start: attribution.unwrap_or(content_start),
        content_start,
    })
}

/// The header that opens the trailing quote. A header with nothing above it
/// is the text's own, as when the text is itself a quoted message, so the one
/// after it is looked for.
fn find_quote_header(lines: &[&str]) -> Option<QuoteHeader> {
    let mut header = find_first_header(lines, 0)?;

    while !has_text_before(lines, header.start) {
        header = find_first_header(lines, header.end)?;
    }

    Some(header)
}

fn find_quote_span(lines: &[&str]) -> Option<QuoteSpan> {
    if lines.len() > MAX_QUOTE_SCAN_LINES {
        return None;
    }

    // A forwarded message is the point of the message, not a copy of one
    // already in the conversation. A forward inside the quote is only history.
    let forward = lines
        .iter()
        .position(|line| is_forward_separator_line(line));
    let is_before_forward = |start: usize| forward.is_none_or(|forward| forward > start);

    if let Some(header) = find_quote_header(lines)
        && let Some(start) = header_quote_start(lines, &header)
        && is_before_forward(start)
    {
        return Some(QuoteSpan {
            start,
            content_start: header.end,
        });
    }

    trailing_quote_span(lines)
        .filter(|span| has_text_before(lines, span.start) && is_before_forward(span.start))
}

/// The index of the line where the quoted earlier messages at the end of a
/// body begin, or nothing when there are none to set apart: the body quotes
/// nothing, is nothing but quote, forwards a message, or answers inline.
#[must_use]
pub fn find_quoted_text_start(lines: &[&str]) -> Option<usize> {
    find_quote_span(lines).map(|span| span.start)
}

/// Whether any line may be a quote or stand above one, wherever it is and whoever answers below it.
/// Unlike [`find_quoted_text_start`], which leaves a message whole when it is unsure, this then says
/// yes.
pub(crate) fn has_signs_of_quote(text: &str) -> bool {
    let lines: Vec<&str> = text.split('\n').collect();

    headers::has_forward_separator(text)
        || lines.iter().enumerate().any(|(index, line)| {
            is_quoted(line)
                || is_quote_header_line(line)
                || is_outlook_header_at(&lines, index)
                || lines
                    .get(index + 1)
                    .is_some_and(|next| is_wrapped_attribution(line, next))
        })
}

/// One level of `>` taken off a line, with the space after it.
fn without_quote_mark(line: &str) -> &str {
    trim_start(line)
        .strip_prefix('>')
        .map_or(line, |rest| rest.strip_prefix(is_space).unwrap_or(rest))
}

/// What follows an Outlook header's From line without the block's other
/// fields: Sent, To, Subject and the like.
fn header_field_count(header: &[&str], rest: &[&str]) -> usize {
    if !header
        .iter()
        .any(|line| is_outlook_from_line(line) || is_original_message_line(line))
    {
        return 0;
    }

    rest.iter()
        .take(MAX_HEADER_FIELDS)
        .take_while(|line| is_header_field_line(line))
        .count()
}

/// The first line that says something: only spaces, tabs and carriage returns
/// make a blank line here, as in the TypeScript app.
fn without_leading_blank_lines(mut text: &str) -> &str {
    while let Some((line, rest)) = text.split_once('\n') {
        if !line
            .bytes()
            .all(|byte| matches!(byte, b' ' | b'\t' | b'\r'))
        {
            break;
        }

        text = rest;
    }

    text
}

#[derive(Clone, PartialEq, Eq)]
pub struct QuotedText {
    pub sender: QuoteSender,
    /// What the quoted message said, without its header or quote marks.
    pub text: String,
}

/// A plain-text body and the chain of messages quoted at its end.
#[derive(Clone, PartialEq, Eq)]
pub struct QuotedTextChain {
    /// The message's own text, without the blank lines that ended it.
    pub reply: String,
    /// Each earlier message it quotes, nearest first.
    pub quotes: Vec<QuotedText>,
}

impl std::fmt::Debug for QuotedText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QuotedText")
            .field("sender", &self.sender)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for QuotedTextChain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QuotedTextChain")
            .field("quotes", &self.quotes)
            .finish_non_exhaustive()
    }
}

/// The messages quoted from a span on, nearest first. Each is what that
/// message said: its header and one level of `>` removed, and without the
/// older messages it quoted in turn.
fn unpack_quotes(lines: &[&str], span: &QuoteSpan) -> Vec<QuotedText> {
    let mut quotes = Vec::new();
    let mut quoted = lines[span.start..].to_vec();
    let mut content_at = span.content_start - span.start;

    loop {
        let (header, rest) = quoted.split_at(content_at);

        let mut content: Vec<&str> = if rest
            .iter()
            .find(|line| !is_blank(line))
            .is_some_and(|line| is_quoted(line))
        {
            rest.iter().map(|line| without_quote_mark(line)).collect()
        } else {
            rest[header_field_count(header, rest)..].to_vec()
        };

        let older = if quotes.len() + 1 < MAX_QUOTE_DEPTH {
            find_quote_span(&content)
        } else {
            None
        };

        let own = older
            .as_ref()
            .map_or(content.as_slice(), |older| &content[..older.start]);

        quotes.push(QuotedText {
            sender: parse_quote_sender(&quoted),
            text: trim_end(without_leading_blank_lines(&own.join("\n"))).to_owned(),
        });

        let Some(older) = older else {
            return quotes;
        };

        quoted = content.split_off(older.start);
        content_at = older.content_start - older.start;
    }
}

/// A plain-text body and the chain of messages quoted at its end, if any.
#[must_use]
pub fn split_quoted_text_chain(text: &str) -> Option<QuotedTextChain> {
    let lines: Vec<&str> = text.split('\n').collect();
    let span = find_quote_span(&lines)?;

    Some(QuotedTextChain {
        reply: trim_end(&lines[..span.start].join("\n")).to_owned(),
        quotes: unpack_quotes(&lines, &span),
    })
}
