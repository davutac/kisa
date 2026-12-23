//! What Gmail's receiving servers concluded about a message's sender, read from the headers Gmail
//! stores with it. Everything else in a message's headers was written by whoever sent it.

use std::net::IpAddr;
use std::sync::LazyLock;

use kisa_mail::headers::header_value;
use kisa_mail::store::MessageHeader;
use kisa_text::{utf16, whitespace};
use regex::Regex;

const MAX_DOMAIN: usize = 253;
const MAX_SELECTOR: usize = 63;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GmailAuthentication {
    /// Whether Gmail validated a BIMI record aligned with the sender.
    pub bimi_passed: bool,
    /// The From domain that DMARC authenticated.
    pub domain: String,
    /// Whether that domain's DMARC policy is strict enough for BIMI.
    pub has_eligible_dmarc_policy: bool,
    /// The BIMI selector Gmail reports, or `default`.
    pub selector: String,
}

/// Whether Gmail authenticated the domain of this From address.
pub fn is_authenticated_sender(from: &str, headers: &[MessageHeader]) -> bool {
    extract_sender_domain(from)
        .is_some_and(|domain| gmail_authentication(headers, &domain).is_some())
}

/// The domain of a From address, which may be a bare address or `Name <address>`.
pub fn extract_sender_domain(from: &str) -> Option<String> {
    static IN_BRACKETS: LazyLock<Regex> =
        LazyLock::new(|| compile(r#"<SPACE*[^<>@NOSPACE]+@([^<>,;@"'NOSPACE]+)SPACE*>"#));
    static ANYWHERE: LazyLock<Regex> = LazyLock::new(|| compile(r#"@([^<>,;@"'NOSPACE]+)"#));

    let domain = first_group(&IN_BRACKETS, from)
        .or_else(|| first_group(&ANYWHERE, from))?
        .trim_end_matches('.')
        .to_lowercase();

    let is_domain = !utf16::is_longer_than(&domain, MAX_DOMAIN)
        && domain.contains('.')
        && domain.parse::<IpAddr>().is_err();

    is_domain.then_some(domain)
}

/// Reads Gmail's verdict on the sender: an aligned DMARC pass for the From domain in Gmail's own
/// `Authentication-Results`, or `None` without one.
///
/// Gmail adds that header above every header a message arrives with, so only the topmost
/// `Authentication-Results` can be Gmail's. A sender can write a lookalike lower down, and a message
/// that reached the mailbox without passing Gmail's receiving servers carries no Gmail header at
/// all; reading anything below the top would accept either.
pub fn gmail_authentication(
    headers: &[MessageHeader],
    sender_domain: &str,
) -> Option<GmailAuthentication> {
    static DMARC_PASS: LazyLock<Regex> = LazyLock::new(|| property_list("dmarc=pass"));
    static HEADER_FROM: LazyLock<Regex> = LazyLock::new(|| property(r"header\.from"));

    let authentication = header_value(headers, "authentication-results")?;

    if !is_from_gmail(authentication) {
        return None;
    }

    let dmarc = first_group(&DMARC_PASS, authentication)?;
    let domain = first_group(&HEADER_FROM, dmarc)?.to_lowercase();

    if !is_aligned(sender_domain, &domain) {
        return None;
    }

    let (bimi_passed, selector) = bimi_authentication(authentication, sender_domain);

    Some(GmailAuthentication {
        bimi_passed,
        domain,
        has_eligible_dmarc_policy: has_eligible_dmarc_policy(dmarc),
        selector,
    })
}

/// Whether the header names Gmail's servers as the ones that wrote it.
fn is_from_gmail(authentication: &str) -> bool {
    authentication
        .split_once(';')
        .is_some_and(|(server, _)| whitespace::trim(server).eq_ignore_ascii_case("mx.google.com"))
}

fn is_aligned(domain: &str, authenticated: &str) -> bool {
    domain
        .strip_suffix(authenticated)
        .is_some_and(|above| above.is_empty() || above.ends_with('.'))
}

fn bimi_authentication(authentication: &str, sender_domain: &str) -> (bool, String) {
    static BIMI_PASS: LazyLock<Regex> = LazyLock::new(|| property_list("bimi=pass"));
    static DOMAIN: LazyLock<Regex> = LazyLock::new(|| property(r"header\.d"));
    static SELECTOR: LazyLock<Regex> = LazyLock::new(|| property(r"header\.selector"));

    let properties = first_group(&BIMI_PASS, authentication).unwrap_or_default();
    let selector =
        first_group(&SELECTOR, properties).map_or_else(|| "default".to_owned(), str::to_lowercase);
    let passed = first_group(&DOMAIN, properties)
        .is_some_and(|domain| is_aligned(sender_domain, &domain.to_lowercase()))
        && is_selector(&selector);

    (passed, selector)
}

/// Lower-case letters and digits, with hyphens between them.
fn is_selector(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_SELECTOR
        && !text.starts_with('-')
        && !text.ends_with('-')
        && text
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn has_eligible_dmarc_policy(properties: &str) -> bool {
    static POLICY: LazyLock<Regex> = LazyLock::new(|| policy("p"));
    static SUBDOMAIN_POLICY: LazyLock<Regex> = LazyLock::new(|| policy("sp"));
    static PERCENTAGE: LazyLock<Regex> =
        LazyLock::new(|| compile(r"(?i)(?:^|[^WORD])pct=([0-9]{1,3})(?:[^WORD]|$)"));

    let is = |found: Option<&str>, policy: &str| {
        found.is_some_and(|found| found.eq_ignore_ascii_case(policy))
    };
    let policy = first_group(&POLICY, properties);

    if is(first_group(&SUBDOMAIN_POLICY, properties), "none") {
        return false;
    }

    is(policy, "reject")
        || (is(policy, "quarantine")
            && first_group(&PERCENTAGE, properties).is_none_or(|percentage| percentage == "100"))
}

// ---------------------------------------------------------------- Patterns

/// Everything up to the next semicolon after a result such as `dmarc=pass`.
fn property_list(result: &str) -> Regex {
    compile(&format!("(?i)(?:^|[^WORD]){result}(?:([^;WORD][^;]*)|;|$)"))
}

/// The value of a property such as `header.from`.
fn property(name: &str) -> Regex {
    compile(&format!("(?i)(?:^|[^WORD]){name}=([^;NOSPACE]+)"))
}

fn policy(name: &str) -> Regex {
    compile(&format!(
        "(?i)(?:^|[^WORD]){name}=(none|quarantine|reject)(?:[^WORD]|$)"
    ))
}

/// Compiles a pattern in which `WORD`, `SPACE` and `NOSPACE` stand for JavaScript's character
/// classes: what `\w` matches when case is ignored, `\s`, and `\s` inside a negated set.
fn compile(pattern: &str) -> Regex {
    const SPACES: &str = r"\t\n\x0B\x0C\r \x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}";

    let pattern = pattern
        .replace("NOSPACE", SPACES)
        .replace("SPACE", &format!("[{SPACES}]"))
        .replace("WORD", r"0-9A-Za-z_\x{17F}\x{212A}");

    Regex::new(&pattern).expect("the patterns of this module compile")
}

/// What a pattern's group took; empty when the pattern matched without it.
fn first_group<'a>(pattern: &Regex, text: &'a str) -> Option<&'a str> {
    let found = pattern.captures(text)?;

    Some(found.get(1).map_or("", |group| group.as_str()))
}
