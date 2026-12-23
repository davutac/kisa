use kisa_contracts::MAX_SIGNATURE_URL_LENGTH;
use kisa_text::{utf16, whitespace};
use url::Url;

/// A web address in its canonical form, `https` assumed when no scheme is typed. `None` for
/// anything a recipient should not be sent to by a click: another scheme, or no address at all.
///
/// An address can grow past the limit when its characters are percent-encoded. Such a one is
/// refused too, because a stored signature with a field over its limit cannot be read back.
pub fn normalize_signature_url(raw: &str) -> Option<String> {
    let typed = whitespace::trim(raw);

    if typed.is_empty() || utf16::is_longer_than(typed, MAX_SIGNATURE_URL_LENGTH) {
        return None;
    }

    let parsed = if has_scheme(typed) {
        Url::parse(typed)
    } else {
        Url::parse(&format!("https://{typed}"))
    }
    .ok()?;

    (matches!(parsed.scheme(), "http" | "https")
        && parsed.as_str().len() <= MAX_SIGNATURE_URL_LENGTH)
        .then(|| parsed.into())
}

/// `^[a-z][a-z\d+.-]*:`, ignoring case. A host with a port, `localhost:3000`, has a scheme by this.
fn has_scheme(text: &str) -> bool {
    text.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|first: char| first.is_ascii_alphabetic())
            && scheme
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'.' | b'-'))
    })
}

/// An address as a link's text: no scheme, `www.`, query or lone slash.
pub(super) fn url_label(url: &str) -> String {
    let Ok(parsed) = Url::parse(url) else {
        return url.to_owned();
    };
    let host = parsed.host_str().unwrap_or_default();
    let path = match parsed.path() {
        "/" => "",
        path => path,
    };

    format!("{}{path}", host.strip_prefix("www.").unwrap_or(host))
}
