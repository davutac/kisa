//! Finds web and email addresses in text the way linkifyjs does, which Tiptap uses: first into
//! tokens, then a state machine over the tokens keeps the longest address it can complete.

pub(crate) struct Found {
    pub start: usize,
    pub end: usize,
    pub text: String,
    pub href: String,
}

pub(crate) enum Piece {
    Text(String),
    Link(Found),
}

pub(crate) fn find(text: &str) -> Vec<Found> {
    pieces(text)
        .into_iter()
        .filter_map(|piece| match piece {
            Piece::Link(found) => Some(found),
            Piece::Text(_) => None,
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Part of a host name: letters, digits or an emoji.
    Word,
    Number,
    TopLevel,
    Localhost,
    /// `mailto` and `file`, which only need a colon.
    Scheme,
    /// `http`, `https`, `ftp` and `ftps`, which need `://`.
    SlashScheme,
    Symbol(char),
    /// Any other single character.
    Other,
    Space,
}

struct Token {
    kind: Kind,
    start: usize,
    end: usize,
}

fn tokens(text: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let start = text.len() - rest.len();
        let run = |allowed: &dyn Fn(char) -> bool| rest.find(|c| !allowed(c)).unwrap_or(rest.len());
        let (kind, len) = if first.is_ascii_alphabetic() {
            let len = run(&|c| c.is_ascii_alphanumeric());
            (word_kind(&rest[..len]), len)
        } else if first.is_ascii_digit() {
            let digits = run(&|c| c.is_ascii_digit());
            let len = run(&|c| c.is_ascii_alphanumeric());
            if len > digits {
                (Kind::Word, len)
            } else {
                (Kind::Number, digits)
            }
        } else if first.is_alphabetic() {
            let letters = run(&|c| c.is_alphabetic() && !c.is_ascii());
            let len = run(&|c| (c.is_alphabetic() && !c.is_ascii()) || c.is_ascii_digit());
            let kind = if letters == len && is_top_level(&rest[..len]) {
                Kind::TopLevel
            } else {
                Kind::Word
            };
            (kind, len)
        } else if first == '\u{fffc}' || first.is_whitespace() {
            (Kind::Space, first.len_utf8())
        } else if is_emoji(first) {
            (
                Kind::Word,
                run(&|c| is_emoji(c) || matches!(c, '\u{fe0f}' | '\u{200d}')),
            )
        } else if SYMBOLS.contains(first) {
            (Kind::Symbol(first), first.len_utf8())
        } else {
            (Kind::Other, first.len_utf8())
        };
        out.push(Token {
            kind,
            start,
            end: start + len,
        });
        rest = &rest[len..];
    }
    out
}

const SYMBOLS: &str = "'{}[]()<>（）「」『』＜＞&*@`^:,$.=!-%|+#?\"/;~_\\・";

fn word_kind(word: &str) -> Kind {
    match word.to_ascii_lowercase().as_str() {
        "localhost" => Kind::Localhost,
        "mailto" | "file" => Kind::Scheme,
        "http" | "https" | "ftp" | "ftps" => Kind::SlashScheme,
        word if is_top_level(word) => Kind::TopLevel,
        _ => Kind::Word,
    }
}

fn is_top_level(label: &str) -> bool {
    // The public suffix list has only rules for names below these.
    const WILDCARDS: [&str; 9] = ["bd", "ck", "er", "fk", "jm", "kh", "mm", "np", "pg"];
    let label = label.to_lowercase();
    WILDCARDS.contains(&label.as_str())
        || psl::suffix(label.as_bytes()).is_some_and(|suffix| {
            suffix.is_known()
                && suffix.typ() == Some(psl::Type::Icann)
                && suffix.as_bytes() == label.as_bytes()
        })
}

fn is_emoji(c: char) -> bool {
    matches!(c, '\u{1f000}'..='\u{1faff}' | '\u{2600}'..='\u{27bf}' | '\u{2b00}'..='\u{2bff}' | '\u{2300}'..='\u{23ff}' | '©' | '®' | '™')
}

const BRACKETS: [(char, char); 8] = [
    ('{', '}'),
    ('[', ']'),
    ('(', ')'),
    ('<', '>'),
    ('（', '）'),
    ('「', '」'),
    ('『', '』'),
    ('＜', '＞'),
];

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum State {
    Start,
    Localpart,
    LocalpartDot,
    LocalpartAt,
    EmailDomain,
    EmailDomainDot,
    EmailDomainHyphen,
    Email,
    Domain,
    DomainHyphen,
    DomainDot,
    /// `example.com`: a complete address already.
    Host,
    HostColon,
    HostPort,
    Scheme,
    SchemeColon,
    SlashScheme,
    SlashSchemeColon,
    SlashSchemeSlash,
    UrlPrefix,
    Url,
    /// After punctuation an address can hold but not end with.
    UrlPunctuation,
    /// Inside the bracket pair with this index.
    Open(u8),
    OpenText(u8),
    OpenPunctuation(u8),
}

impl State {
    fn completes(self) -> bool {
        matches!(
            self,
            State::Email | State::Host | State::HostPort | State::Url | State::OpenText(_)
        )
    }

    /// One bit for each state.
    fn bit(self) -> u64 {
        1 << match self {
            State::Start => 0,
            State::Localpart => 1,
            State::LocalpartDot => 2,
            State::LocalpartAt => 3,
            State::EmailDomain => 4,
            State::EmailDomainDot => 5,
            State::EmailDomainHyphen => 6,
            State::Email => 7,
            State::Domain => 8,
            State::DomainHyphen => 9,
            State::DomainDot => 10,
            State::Host => 11,
            State::HostColon => 12,
            State::HostPort => 13,
            State::Scheme => 14,
            State::SchemeColon => 15,
            State::SlashScheme => 16,
            State::SlashSchemeColon => 17,
            State::SlashSchemeSlash => 18,
            State::UrlPrefix => 19,
            State::Url => 20,
            State::UrlPunctuation => 21,
            State::Open(pair) => 22 + pair,
            State::OpenText(pair) => 30 + pair,
            State::OpenPunctuation(pair) => 38 + pair,
        }
    }

    fn next(self, token: Kind) -> Option<State> {
        use Kind::Symbol;
        let word = matches!(
            token,
            Kind::Word
                | Kind::Number
                | Kind::TopLevel
                | Kind::Localhost
                | Kind::Scheme
                | Kind::SlashScheme
        );
        let local = is_local_symbol(token);
        let after_domain = || match token {
            Symbol('-') => Some(State::DomainHyphen),
            Symbol('.') => Some(State::DomainDot),
            Symbol('@') => Some(State::LocalpartAt),
            _ if word => Some(State::Domain),
            _ if local => Some(State::Localpart),
            _ => None,
        };
        match self {
            State::Start => match token {
                Kind::Localhost => Some(State::Host),
                Kind::Scheme => Some(State::Scheme),
                Kind::SlashScheme => Some(State::SlashScheme),
                Symbol('~') => Some(State::Localpart),
                _ => word.then_some(State::Domain),
            },
            State::Localpart => match token {
                Symbol('@') => Some(State::LocalpartAt),
                Symbol('.') => Some(State::LocalpartDot),
                _ => (word || local).then_some(State::Localpart),
            },
            State::LocalpartDot => (word || local).then_some(State::Localpart),
            State::LocalpartAt => match token {
                Kind::Localhost => Some(State::Email),
                _ => word.then_some(State::EmailDomain),
            },
            State::EmailDomain | State::Email => match token {
                Symbol('.') => Some(State::EmailDomainDot),
                Symbol('-') => Some(State::EmailDomainHyphen),
                _ => word.then_some(State::EmailDomain),
            },
            State::EmailDomainDot => match token {
                Kind::TopLevel => Some(State::Email),
                _ => word.then_some(State::EmailDomain),
            },
            State::EmailDomainHyphen => match token {
                Symbol('-') => Some(State::EmailDomainHyphen),
                _ => word.then_some(State::EmailDomain),
            },
            State::Domain => after_domain(),
            State::DomainHyphen => match token {
                Symbol('.') => Some(State::LocalpartDot),
                _ => after_domain(),
            },
            State::DomainDot => match token {
                Kind::TopLevel => Some(State::Host),
                _ if word => Some(State::Domain),
                _ => local.then_some(State::Localpart),
            },
            State::Host => match token {
                Symbol(':') => Some(State::HostColon),
                Symbol('/' | '#') => Some(State::Url),
                Symbol('?') => Some(State::UrlPunctuation),
                _ => after_domain(),
            },
            State::HostColon => (token == Kind::Number).then_some(State::HostPort),
            State::HostPort => match token {
                Symbol('/' | '#') => Some(State::Url),
                Symbol('?') => Some(State::UrlPunctuation),
                _ => None,
            },
            State::Scheme | State::SlashScheme => match token {
                Symbol(':') if self == State::Scheme => Some(State::SchemeColon),
                Symbol(':') => Some(State::SlashSchemeColon),
                Symbol('@') => Some(State::LocalpartAt),
                Symbol('.') => Some(State::DomainDot),
                Symbol('-') => Some(State::DomainHyphen),
                _ => word.then_some(State::Domain),
            },
            State::SchemeColon => {
                (word || matches!(token, Symbol('/' | '?'))).then_some(State::Url)
            }
            State::SlashSchemeColon => (token == Symbol('/')).then_some(State::SlashSchemeSlash),
            State::SlashSchemeSlash => (token == Symbol('/')).then_some(State::UrlPrefix),
            State::UrlPrefix => {
                (word || is_url_end(token) || token == Symbol('%')).then_some(State::Url)
            }
            State::Url | State::UrlPunctuation => {
                if let Some(pair) = pair_opened_by(token) {
                    Some(State::Open(pair))
                } else if word || is_url_end(token) {
                    Some(State::Url)
                } else {
                    is_url_middle(token).then_some(State::UrlPunctuation)
                }
            }
            State::Open(pair) | State::OpenText(pair) | State::OpenPunctuation(pair) => {
                if token == Symbol(BRACKETS[usize::from(pair)].1) {
                    Some(State::Url)
                } else if word || is_url_end(token) {
                    Some(State::OpenText(pair))
                } else {
                    is_url_middle(token).then_some(State::OpenPunctuation(pair))
                }
            }
        }
    }
}

/// Symbols allowed in the part of an email address before the `@`.
fn is_local_symbol(token: Kind) -> bool {
    match token {
        Kind::Symbol(c) => "&'*\\`^$=-{}%|+#?/~_".contains(c),
        kind => kind == Kind::Other,
    }
}

/// Symbols an address can end with.
fn is_url_end(token: Kind) -> bool {
    match token {
        Kind::Symbol(c) => "&*@\\`^$=-|+#/~_".contains(c),
        kind => kind == Kind::Other,
    }
}

fn is_url_middle(token: Kind) -> bool {
    matches!(token, Kind::Symbol(c) if "':,.!%?\";<>{}[]()（）「」『』＜＞".contains(c))
}

fn pair_opened_by(token: Kind) -> Option<u8> {
    let Kind::Symbol(c) = token else { return None };
    (0u8..)
        .zip(BRACKETS)
        .find(|(_, (open, _))| *open == c)
        .map(|(pair, _)| pair)
}

/// The whole text, cut into links and what is between them.
pub(crate) fn pieces(text: &str) -> Vec<Piece> {
    let tokens = tokens(text);
    let mut out = Vec::new();
    let mut plain_from = 0;
    // The states that lead nowhere from each token on. Without it, a long `a.a.a.a` would be
    // walked to its end again from every one of its words.
    let mut dead = vec![0u64; tokens.len() + 1];
    let mut at = 0;
    while at < tokens.len() {
        let (mut state, mut cursor) = (State::Start, at);
        let mut complete = None;
        let mut visited: Vec<(usize, State)> = Vec::new();
        while let Some(next) = tokens.get(cursor).and_then(|token| state.next(token.kind)) {
            state = next;
            cursor += 1;
            if state.completes() {
                complete = Some((cursor, state));
                visited.clear();
            } else {
                visited.push((cursor, state));
                if dead[cursor] & state.bit() != 0 {
                    break;
                }
            }
        }
        for (cursor, state) in visited {
            dead[cursor] |= state.bit();
        }
        let Some((end, state)) = complete else {
            at += 1;
            continue;
        };
        let (from, to) = (tokens[at].start, tokens[end - 1].end);
        if plain_from < from {
            out.push(Piece::Text(text[plain_from..from].to_owned()));
        }
        let value = &text[from..to];
        let has_scheme = tokens[at].kind != Kind::Localhost
            && tokens
                .get(at + 1)
                .is_some_and(|t| t.kind == Kind::Symbol(':'))
            && end > at + 1;
        let href = match state {
            State::Email => format!("mailto:{value}"),
            _ if has_scheme => value.to_owned(),
            _ => format!("http://{value}"),
        };
        out.push(Piece::Link(Found {
            start: from,
            end: to,
            text: value.to_owned(),
            href,
        }));
        plain_from = to;
        at = end;
    }
    if plain_from < text.len() {
        out.push(Piece::Text(text[plain_from..].to_owned()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Deserialize)]
    struct Case {
        input: String,
        links: Vec<(String, String)>,
    }

    #[test]
    fn finds_what_linkifyjs_finds() -> Result<(), serde_json::Error> {
        let cases: Vec<Case> = serde_json::from_str(include_str!("../tests/fixtures/links.json"))?;
        let mut wrong = Vec::new();
        for case in &cases {
            let found: Vec<_> = find(&case.input)
                .into_iter()
                .map(|found| (found.text, found.href))
                .collect();
            if found != case.links {
                wrong.push(format!("{:?}: {found:?}, not {:?}", case.input, case.links));
            }
        }
        assert!(
            wrong.is_empty(),
            "{} of {}\n{}",
            wrong.len(),
            cases.len(),
            wrong.join("\n")
        );
        Ok(())
    }
}
