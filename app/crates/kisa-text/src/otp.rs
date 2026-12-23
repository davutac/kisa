//! The `OTP-Token` header: a code its sender marked as one, for a named HTTPS origin.

use std::net::{Ipv4Addr, Ipv6Addr};

use crate::one_time_code::OneTimeCode;
use crate::structured_field::parse_string_item;
use crate::utf16;

pub const OTP_TOKEN_HEADER: &str = "otp-token";

/// Bounds what a sender can put on the clipboard, even after a deliberate click.
const MAX_CODE: usize = 64;
const MAX_FIELD: usize = 4096;

pub fn is_otp_header(name: &str) -> bool {
    name.eq_ignore_ascii_case(OTP_TOKEN_HEADER)
}

/// Reads the code from a message's headers, given as names and values. A message with two such
/// fields has none: one of them may not be the sender's.
pub fn read_otp_token<'a>(
    headers: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Option<OneTimeCode> {
    let mut values = headers
        .into_iter()
        .filter(|(name, _)| is_otp_header(name))
        .map(|(_, value)| value);
    let value = values.next()?;

    if values.next().is_some() || utf16::is_longer_than(value, MAX_FIELD) {
        return None;
    }

    let (code, origin) = parse_string_item(value, "origin")?;

    (is_code(&code) && is_https_origin(&origin)).then(|| OneTimeCode::new(code))
}

/// Drops every OTP field unless together they are one valid field. The thread projection relies on
/// every stored OTP field being valid.
pub fn retain_valid_otp_headers<H>(headers: &mut Vec<H>, field: impl Fn(&H) -> (&str, &str)) {
    if read_otp_token(headers.iter().map(&field)).is_none() {
        headers.retain(|header| !is_otp_header(field(header).0));
    }
}

/// Letters and digits in groups joined by one space, underscore or hyphen.
fn is_code(text: &str) -> bool {
    text.len() <= MAX_CODE
        && text
            .split([' ', '_', '-'])
            .all(|group| !group.is_empty() && group.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// Whether the text is an HTTPS origin exactly as a browser writes it: no path, no default port,
/// and a host already in its canonical form.
fn is_https_origin(text: &str) -> bool {
    let Some(authority) = text.strip_prefix("https://") else {
        return false;
    };

    if let Some(bracketed) = authority.strip_prefix('[') {
        return bracketed.split_once(']').is_some_and(|(host, after)| {
            is_canonical_ipv6(host) && after.strip_prefix(':').map_or(after.is_empty(), is_port)
        });
    }

    match authority.split_once(':') {
        Some((host, port)) => is_canonical_host(host) && is_port(port),
        None => is_canonical_host(authority),
    }
}

/// A port a browser would keep: 443 is the default and disappears.
fn is_port(text: &str) -> bool {
    text.parse::<u16>()
        .is_ok_and(|port| port != 443 && port.to_string() == text)
}

fn is_canonical_host(host: &str) -> bool {
    if host.is_empty() || !host.bytes().all(is_canonical_host_byte) {
        return false;
    }

    // A browser reads a host whose last label is a number as an IPv4 address.
    let labels = host.strip_suffix('.').unwrap_or(host);
    let last = labels.rsplit('.').next().unwrap_or_default();
    let is_hex = last
        .strip_prefix("0x")
        .is_some_and(|digits| digits.bytes().all(|byte| byte.is_ascii_hexdigit()));
    let is_decimal = !last.is_empty() && last.bytes().all(|byte| byte.is_ascii_digit());

    !(is_hex || is_decimal) || host.parse::<Ipv4Addr>().is_ok()
}

/// The URL standard's forbidden domain code points, and capitals, which a browser lowers.
fn is_canonical_host_byte(byte: u8) -> bool {
    byte.is_ascii_graphic() && !byte.is_ascii_uppercase() && !b"#/:<>?@[\\]^|%".contains(&byte)
}

/// Rust and browsers write IPv6 addresses alike, except that a browser never uses dotted decimal.
fn is_canonical_ipv6(host: &str) -> bool {
    host.parse::<Ipv6Addr>().is_ok_and(|address| {
        let canonical = if address.to_ipv4_mapped().is_some() {
            let [.., high, low] = address.segments();
            format!("::ffff:{high:x}:{low:x}")
        } else {
            address.to_string()
        };

        canonical == host
    })
}
