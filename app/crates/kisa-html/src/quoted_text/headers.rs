//! The lines clients write above a quote: an attribution ("On …, Jonas
//! wrote:"), an Outlook header block, or an "Original Message" separator.
//! docs/research/2026-11-27-quoted-replies.md records where each comes from.
//!
//! Each reads one line of bounded length. What may stand between a pattern's
//! fixed words is measured rather than put in a regex: a counted repeat of 300
//! would make an automaton large enough to be slow on every line.

use std::sync::LazyLock;

use regex::Regex;

use crate::js_text::{is_blank, is_line_terminator, is_longer_than, is_space, js_space, trim};
use crate::pattern;

/// A longer line is ordinary text, never a header.
pub(crate) const MAX_HEADER_LINE_LENGTH: usize = 400;

/// How many fields of an Outlook header block are passed over.
pub(crate) const MAX_HEADER_FIELDS: usize = 8;

/// The most characters that may stand where a pattern takes anything.
const MAX_ANY: usize = 300;

/// Whether text could stand where a pattern takes anything: something, on
/// one line, and not too much of it.
fn is_any(text: &str) -> bool {
    !text.is_empty()
        && !text.contains(is_line_terminator)
        && text.chars().take(MAX_ANY + 1).count() <= MAX_ANY
}

/// Text with one white space character taken off its start.
fn after_space(text: &str) -> Option<&str> {
    text.strip_prefix(is_space)
}

/// An attribution's closing words: a verb, and whether the sender's name may
/// follow it before the colon.
struct Verb {
    pattern: Regex,
    may_precede_name: bool,
}

impl Verb {
    fn closing(words: &str) -> Self {
        Self {
            pattern: pattern(&format!("(?i)[{}](?:{words})$", js_space!())),
            may_precede_name: false,
        }
    }

    fn before_name(words: &str) -> Self {
        Self {
            pattern: pattern(&format!("(?i)[{}](?:{words})", js_space!())),
            may_precede_name: true,
        }
    }

    /// Whether some text is anything, then the verb, then its ending.
    fn ends(&self, text: &str) -> bool {
        self.pattern.find_iter(text).any(|verb| {
            is_any(&text[..verb.start()])
                && (!self.may_precede_name || {
                    let rest = &text[verb.end()..];

                    rest == ":"
                        || after_space(rest)
                            .and_then(|name| name.strip_suffix(':'))
                            .is_some_and(is_any)
                })
        })
    }
}

/// Attributions that open with a fixed word.
struct OpeningAttribution {
    opening: Regex,
    verbs: Vec<Verb>,
}

impl OpeningAttribution {
    fn new(opening: &str, verbs: Vec<Verb>) -> Self {
        Self {
            opening: pattern(&format!("(?i)^(?:{opening})[{}]", js_space!())),
            verbs,
        }
    }
}

// Only these are looked for across two lines: one that may start anywhere
// would take the reply's last line into the quote.
static OPENING_ATTRIBUTIONS: LazyLock<Vec<OpeningAttribution>> = LazyLock::new(|| {
    vec![
        // On Wed, Nov 26, 2026 at 12:17 PM Jonas Aalto <jonas@example.com> wrote:
        OpeningAttribution::new("On", vec![Verb::closing("wrote:")]),
        // Am 26.11.2026 um 12:17 schrieb Jonas Aalto <jonas@example.com>:
        OpeningAttribution::new("Am", vec![Verb::before_name("schrieb")]),
        // Le 26 nov. 2026 à 12:17, Jonas Aalto <jonas@example.com> a écrit :
        OpeningAttribution::new(
            "Le",
            vec![Verb::closing(concat!(
                "a[",
                js_space!(),
                "]écrit[",
                js_space!(),
                "]?:"
            ))],
        ),
        // El 26 nov 2026, a las 12:17, Jonas Aalto escribió:
        OpeningAttribution::new("El", vec![Verb::closing("escribió:")]),
        // Em 26 de nov. de 2026, às 12:17, Jonas Aalto escreveu:
        OpeningAttribution::new("Em|Na", vec![Verb::closing("escreveu:")]),
        // Il giorno 26 nov 2026, alle ore 12:17, Jonas Aalto ha scritto:
        OpeningAttribution::new(
            "Il",
            vec![Verb::closing(concat!("ha[", js_space!(), "]scritto:"))],
        ),
        // Op 26 nov 2026 om 12:17 heeft Jonas Aalto het volgende geschreven:
        OpeningAttribution::new(
            "Op",
            vec![Verb::before_name("schreef"), Verb::closing("geschreven:")],
        ),
        // Den 26 nov. 2026 kl. 12:17 skrev Jonas Aalto <jonas@example.com>:
        OpeningAttribution::new("Den|På", vec![Verb::before_name("skrev")]),
        // W dniu 26.11.2026 o 12:17, Jonas Aalto pisze:
        OpeningAttribution::new(
            concat!("W[", js_space!(), "]dniu|Dnia"),
            vec![Verb::before_name("pisze|napisała?")],
        ),
    ]
});

/// A verb right after the sender's address, which may start a line.
static VERBS_AFTER_ADDRESS: LazyLock<Vec<Verb>> = LazyLock::new(|| {
    vec![
        // Jonas Aalto <jonas@example.com> wrote:
        Verb::closing("wrote:"),
        // Jonas Aalto <jonas@example.com> schrieb am 26.11.2026:
        Verb::before_name("schrieb"),
    ]
});

/// Closing words that make an attribution whatever stands before them.
static CLOSING_VERBS: LazyLock<Vec<Verb>> = LazyLock::new(|| {
    vec![
        // 26 Kas 2026 Çar, saat 12:17 tarihinde Jonas Aalto şunu yazdı:
        Verb::closing(concat!("şunu[", js_space!(), "]yazdı:")),
        // 26.11.2026, 12:17, Jonas Aalto пишет:
        Verb::closing("пишет:|написала?:"),
    ]
});

/// 2026年11月26日(水) 12:17 Jonas Aalto <jonas@example.com>:
fn is_japanese_attribution(line: &str) -> bool {
    let Some(rest) = line
        .get(..4)
        .filter(|year| year.bytes().all(|byte| byte.is_ascii_digit()))
        .and_then(|_| line[4..].strip_prefix('年'))
    else {
        return false;
    };

    rest.strip_suffix([':', '：'])
        .and_then(|rest| rest.strip_suffix('>'))
        .is_some_and(is_any)
}

/// Jonas Aalto <jonas@example.com> 于2026年11月26日周三 12:17写道：
fn is_chinese_attribution(line: &str) -> bool {
    line.strip_suffix([':', '：']).is_some_and(|rest| {
        ["のメッセージ", "写道", "寫道"]
            .iter()
            .any(|closing| rest.strip_suffix(closing).is_some_and(is_any))
    })
}

/// 2026년 11월 26일 (수) 오후 12:17, Jonas Aalto <jonas@example.com>님이 작성:
fn is_korean_attribution(line: &str) -> bool {
    line.strip_suffix("작성:")
        .is_some_and(|rest| is_any(rest) || rest.strip_suffix(is_space).is_some_and(is_any))
}

fn is_opening_attribution(line: &str) -> bool {
    OPENING_ATTRIBUTIONS.iter().any(|attribution| {
        attribution.opening.find(line).is_some_and(|opening| {
            let rest = &line[opening.end()..];

            attribution.verbs.iter().any(|verb| verb.ends(rest))
        })
    }) || is_japanese_attribution(line)
}

fn is_floating_attribution(line: &str) -> bool {
    let after_address = line.split_once('@').is_some_and(|(name, rest)| {
        !name.is_empty()
            && name.chars().take(MAX_ANY + 1).count() <= MAX_ANY
            && VERBS_AFTER_ADDRESS.iter().any(|verb| verb.ends(rest))
    });

    after_address
        || CLOSING_VERBS.iter().any(|verb| verb.ends(line))
        || is_chinese_attribution(line)
        || is_korean_attribution(line)
}

static ORIGINAL_MESSAGE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        "(?i)^-{2,}[",
        js_space!(),
        "]?(?:Original Message|Ursprüngliche Nachricht|Message d'origine|Mensaje original|\
         Messaggio originale|Mensagem original|Oorspronkelijk bericht|Originalmeddelande|\
         Oprindelig meddelelse|Opprinnelig melding|Orijinal Mesaj|Исходное сообщение|原始邮件)[",
        js_space!(),
        "]?-{2,}$"
    ))
});

macro_rules! forward_separator {
    () => {
        concat!(
            "-{2,}[",
            js_space!(),
            "]?(?:Forwarded message|Weitergeleitete Nachricht|Message transféré|Mensaje reenviado|\
             Messaggio inoltrato|Mensagem encaminhada|Doorgestuurd bericht|\
             Vidarebefordrat meddelande|Videresendt meddelelse|Videresendt melding|İletilen Mesaj|\
             Пересылаемое сообщение|转发的邮件)[",
            js_space!(),
            "]?-{2,}|Begin forwarded message:|Anfang der weitergeleiteten Nachricht:|\
             Début du message réexpédié[",
            js_space!(),
            "]?:"
        )
    };
}

static FORWARD_SEPARATOR: LazyLock<Regex> =
    LazyLock::new(|| pattern(concat!("(?i)^(?:", forward_separator!(), ")$")));

static FORWARD_SEPARATOR_IN_TEXT: LazyLock<Regex> =
    LazyLock::new(|| pattern(concat!("(?i)", forward_separator!())));

/// Whether a run of text has a forward separator anywhere in it, as a
/// message's text without its lines has.
pub(crate) fn has_forward_separator(text: &str) -> bool {
    FORWARD_SEPARATOR_IN_TEXT.is_match(text)
}

/// The names Outlook gives a header field, each up to its colon.
struct FieldPattern(Regex);

impl FieldPattern {
    fn new(names: &str) -> Self {
        Self(pattern(&format!(
            r"(?i)^\*?(?:{names})[{0}]?\*?[{0}]?[:：]",
            js_space!()
        )))
    }

    fn matches(&self, line: &str) -> bool {
        self.0.find(line).is_some_and(|name| {
            let value = &line[name.end()..];

            is_any(value) || after_space(value).is_some_and(is_any)
        })
    }
}

// Outlook's header block. A "From:" alone is ordinary prose, so it counts only
// with a sent-date field a few lines below it.
static OUTLOOK_FROM: LazyLock<FieldPattern> = LazyLock::new(|| {
    FieldPattern::new(
        "From|Von|De|Da|Van|Från|Fra|Od|Kimden|От|Lähettäjä|发件人|寄件者|差出人|보낸 사람",
    )
});

static OUTLOOK_SENT: LazyLock<FieldPattern> = LazyLock::new(|| {
    FieldPattern::new(
        "Sent|Date|Gesendet|Datum|Envoyé|Enviado|Fecha|Inviato|Data|Verzonden|Skickat|Sendt|\
         Gönderildi|Tarih|Отправлено|Дата|Lähetetty|发送时间|寄件日期|送信日時|보낸 날짜",
    )
});

// A field needs a value, so a greeting that ends in a colon is not one.
static HEADER_FIELD: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"^\*?[^:：]{1,40}[:：]\*?[",
        js_space!(),
        "]*[^",
        js_space!(),
        "]"
    ))
});

// A forward's subject; only the first prefix counts, so "Re: Fwd:" is a reply.
static FORWARD_SUBJECT: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        "(?i)^[",
        js_space!(),
        r"]*(?:\[[^\]]{0,100}\][",
        js_space!(),
        "]*)?(?:Fwd?|WG|TR|RV|ENC|VS|Doorst|PD|İlt|Пересл)[",
        js_space!(),
        "]?:"
    ))
});

/// Whether a subject says the message is a forward, whose quote is the point
/// of it and is never set apart.
#[must_use]
pub fn is_forward_subject(subject: &str) -> bool {
    FORWARD_SUBJECT.is_match(subject)
}

fn as_header_candidate(line: &str) -> Option<&str> {
    let trimmed = trim(line);

    (!trimmed.is_empty() && !is_longer_than(trimmed, MAX_HEADER_LINE_LENGTH)).then_some(trimmed)
}

/// Whether a line opens a quote by itself: an attribution or a separator.
pub(crate) fn is_quote_header_line(line: &str) -> bool {
    as_header_candidate(line).is_some_and(|line| {
        ORIGINAL_MESSAGE.is_match(line)
            || is_opening_attribution(line)
            || is_floating_attribution(line)
    })
}

/// Whether two lines are one attribution that a client wrapped. A line that
/// ends a sentence is the reply's own, even when it opens with "On".
pub(crate) fn is_wrapped_attribution(line: &str, next: &str) -> bool {
    let first = trim(line);

    if first.ends_with(['.', '!', '?']) || is_longer_than(first, MAX_HEADER_LINE_LENGTH) {
        return false;
    }

    let next = trim(next);

    if is_longer_than(next, MAX_HEADER_LINE_LENGTH) {
        return false;
    }

    as_header_candidate(&format!("{first} {next}")).is_some_and(is_opening_attribution)
}

/// Whether a line is an "Original Message" rule, which fields follow.
pub(crate) fn is_original_message_line(line: &str) -> bool {
    as_header_candidate(line).is_some_and(|line| ORIGINAL_MESSAGE.is_match(line))
}

/// How many of the first lines are an attribution: one, two when a client
/// wrapped it, or none.
pub(crate) fn attribution_line_count(lines: &[&str]) -> usize {
    let first = lines.first().copied().unwrap_or("");

    if is_original_message_line(first) {
        0
    } else if is_quote_header_line(first) {
        1
    } else if lines
        .get(1)
        .is_some_and(|second| is_wrapped_attribution(first, second))
    {
        2
    } else {
        0
    }
}

pub(crate) fn is_outlook_from_line(line: &str) -> bool {
    as_header_candidate(line).is_some_and(|line| OUTLOOK_FROM.matches(line))
}

pub(crate) fn is_outlook_sent_line(line: &str) -> bool {
    as_header_candidate(line).is_some_and(|line| OUTLOOK_SENT.matches(line))
}

pub(crate) fn is_forward_separator_line(line: &str) -> bool {
    as_header_candidate(line).is_some_and(|line| FORWARD_SEPARATOR.is_match(line))
}

/// Whether a line could be a field of an Outlook header: "Sent: Monday".
pub(crate) fn is_header_field_line(line: &str) -> bool {
    as_header_candidate(line).is_some_and(|line| HEADER_FIELD.is_match(line))
}

/// The rule Outlook's plain text draws above its header block.
pub(crate) fn is_outlook_rule(line: &str) -> bool {
    let line = trim(line);

    line.len() >= 10 && line.bytes().all(|byte| byte == b'_')
}

pub(crate) fn is_quoted(line: &str) -> bool {
    crate::js_text::trim_start(line).starts_with('>')
}

/// Whether a line is text of the message's own: neither blank nor quoted.
pub(crate) fn is_own_text(line: &str) -> bool {
    !is_blank(line) && !is_quoted(line)
}
