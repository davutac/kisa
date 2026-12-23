//! What a reply or a forward carries of the message it is about.

use jiff::tz::TimeZone;
use kisa_contracts::{EpochMs, HtmlAndText, MessageBody, ThreadMessage};
use kisa_shared::dates::{Dates, Locale};
use kisa_text::html_text::to_index_text;

/// A message being answered or forwarded, as the cache has it.
#[derive(Clone, Copy)]
pub struct QuotedMessage<'a> {
    pub body: &'a MessageBody,
    pub cc: Option<&'a str>,
    pub from: &'a str,
    pub sent_at: EpochMs,
    pub subject: &'a str,
    pub to: Option<&'a str>,
}

impl<'a> From<&'a ThreadMessage> for QuotedMessage<'a> {
    fn from(message: &'a ThreadMessage) -> Self {
        Self {
            body: &message.body,
            cc: message.cc.as_deref(),
            from: &message.from,
            sent_at: message.sent_at,
            subject: &message.subject,
            to: message.to.as_deref(),
        }
    }
}

pub fn reply_body(
    body: &HtmlAndText,
    quoted: QuotedMessage<'_>,
    time_zone: &TimeZone,
) -> HtmlAndText {
    let original = quoted_content(quoted.body);
    let attribution = format!(
        "On {}, {} wrote:",
        attribution_date(quoted.sent_at, time_zone),
        quoted.from
    );
    let quoted_text: Vec<_> = lines(&original.text)
        .map(|line| format!("> {line}"))
        .collect();

    HtmlAndText {
        html: format!(
            "{}<div><br></div><div class=\"gmail_quote\"><div class=\"gmail_attr\">{}<br></div>\
             <blockquote class=\"gmail_quote\">{}</blockquote></div>",
            body.html,
            escape_html(&attribution),
            original.html
        ),
        text: format!("{}\n\n{attribution}\n{}", body.text, quoted_text.join("\n")),
    }
}

pub fn forward_body(
    body: &HtmlAndText,
    quoted: QuotedMessage<'_>,
    time_zone: &TimeZone,
) -> HtmlAndText {
    let original = quoted_content(quoted.body);
    let mut headers = vec![
        "---------- Forwarded message ---------".to_owned(),
        format!("From: {}", quoted.from),
        format!("Date: {}", attribution_date(quoted.sent_at, time_zone)),
        format!("Subject: {}", quoted.subject),
    ];
    headers.extend(quoted.to.map(|to| format!("To: {to}")));
    headers.extend(quoted.cc.map(|cc| format!("Cc: {cc}")));
    let html_headers: Vec<_> = headers.iter().map(|header| escape_html(header)).collect();

    HtmlAndText {
        html: format!(
            "{}<div><br></div><div class=\"gmail_quote\">{}<br><br>{}</div>",
            body.html,
            html_headers.join("<br>"),
            original.html
        ),
        text: format!(
            "{}\n\n{}\n\n{}",
            body.text,
            headers.join("\n"),
            original.text
        ),
    }
}

pub fn reply_subject(subject: &str) -> String {
    with_prefix("Re:", subject)
}

pub fn forward_subject(subject: &str) -> String {
    with_prefix("Fwd:", subject)
}

fn with_prefix(prefix: &str, subject: &str) -> String {
    let has_prefix = subject
        .get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix));

    if has_prefix {
        subject.to_owned()
    } else {
        format!("{prefix} {subject}")
    }
}

/// American English whatever the user's language, like the words around it: the reader of the
/// message is somebody else.
fn attribution_date(at: EpochMs, time_zone: &TimeZone) -> String {
    Dates::new(Locale::american_english(), time_zone.clone()).date_time(at)
}

fn quoted_content(body: &MessageBody) -> HtmlAndText {
    match body.html.as_deref().filter(|html| !html.is_empty()) {
        Some(html) => HtmlAndText {
            html: html.to_owned(),
            text: body.text.clone().unwrap_or_else(|| to_index_text(html)),
        },
        None => {
            let text = body.text.clone().unwrap_or_default();
            let escaped = escape_html(&text);
            let html_lines: Vec<_> = lines(&escaped).collect();

            HtmlAndText {
                html: format!("<div>{}</div>", html_lines.join("<br>")),
                text,
            }
        }
    }
}

/// Every line, an empty last one included, which `str::lines` leaves out.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    let count = text.split('\n').count();

    text.split('\n').enumerate().map(move |(index, line)| {
        if index + 1 == count {
            line
        } else {
            line.strip_suffix('\r').unwrap_or(line)
        }
    })
}

fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
