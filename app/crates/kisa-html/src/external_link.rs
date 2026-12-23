//! The last check on a link before it leaves the app.

/// The address to open in the system browser for a pressed link, or nothing
/// for one that must not leave the app. Only web addresses go: a `file:` or an
/// app's own scheme would act on this computer.
///
/// Takes an address as the web view writes it out: absolute, with everything
/// but printable ASCII escaped. One that is not is refused, not mended.
#[must_use]
pub fn external_link(url: &str) -> Option<&str> {
    let rest = ["https://", "http://"].iter().find_map(|scheme| {
        url.get(..scheme.len())
            .filter(|start| start.eq_ignore_ascii_case(scheme))
            .map(|_| &url[scheme.len()..])
    })?;

    let has_host = !rest.is_empty() && !rest.starts_with(['/', '?', '#', ':', '@']);

    (has_host
        && rest
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && !matches!(byte, b'\\' | b'"' | b'<' | b'>')))
    .then_some(url)
}
