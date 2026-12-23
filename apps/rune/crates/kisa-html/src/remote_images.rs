//! Remote images are the tracking pixels of email: loading one tells the
//! sender the message was opened, and from which address. The document's
//! policy is what actually keeps them out, but a blocked request still leaves
//! a torn image icon behind, so the markup is stripped as well.

use std::borrow::Cow;
use std::sync::LazyLock;

use regex::{Captures, Regex};

use crate::js_text::{is_space, js_space, trim};
use crate::pattern;

pub struct RemoteImageScan<'a> {
    pub has_remote_images: bool,
    pub html: Cow<'a, str>,
}

static ATTRIBUTE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        "(?i)[",
        js_space!(),
        r"](?<name>[a-z0-9_:-]+)[",
        js_space!(),
        "]*=[",
        js_space!(),
        r#"]*(?<value>"[^"]*"|'[^']*'|[^"'`<=>"#,
        js_space!(),
        "]+)"
    ))
});

static CSS_URL: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"(?i)url\([",
        js_space!(),
        r#"]*(?:"(?<double>[^"]*)"|'(?<single>[^']*)'|(?<bare>[^"'()"#,
        js_space!(),
        "]+))[",
        js_space!(),
        r"]*\)"
    ))
});

const IMAGE_TAGS: [&str; 6] = ["image", "img", "input", "picture", "source", "video"];

fn starts_with_ignore_case(text: &str, prefix: &str) -> bool {
    text.as_bytes()
        .get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix.as_bytes()))
}

fn is_remote_url(value: &str) -> bool {
    let url = trim(value);

    ["//", "http://", "https://"]
        .iter()
        .any(|prefix| starts_with_ignore_case(url, prefix))
}

fn unquote(value: &str) -> &str {
    ['"', '\'']
        .iter()
        .find_map(|quote| value.strip_prefix(*quote)?.strip_suffix(*quote))
        .unwrap_or(value)
}

fn is_remote_image_attribute(tag: &str, name: &str, value: &str) -> bool {
    let url = unquote(value);

    if name.eq_ignore_ascii_case("background") {
        return is_remote_url(url);
    }

    if !IMAGE_TAGS
        .iter()
        .any(|image| image.eq_ignore_ascii_case(tag))
    {
        return false;
    }

    // A source set lists several candidates for the same picture, so one
    // remote candidate is enough to make the whole attribute unsafe.
    if name.eq_ignore_ascii_case("srcset") {
        return url.split(',').any(is_remote_url);
    }

    (name.eq_ignore_ascii_case("poster") || name.eq_ignore_ascii_case("src")) && is_remote_url(url)
}

/// Takes the remote image attributes out of every tag. A tag is a `<` and a
/// letter up to the next `>`, so a `>` inside an attribute ends it early; what
/// that leaves behind is the policy's to block.
fn strip_attributes<'a>(html: &'a str, has_remote_images: &mut bool) -> Cow<'a, str> {
    let mut result = String::new();
    let mut copied = 0;
    let mut from = 0;

    // Every turn moves past what it read, so the scan stays linear however
    // many `<` a message is made of.
    while let Some(open) = html[from..].find('<').map(|offset| from + offset) {
        let name_start = open + 1;

        if !html[name_start..].starts_with(|c: char| c.is_ascii_alphabetic()) {
            from = name_start;
            continue;
        }

        let Some(name_len) = html[name_start..].find(|c: char| is_space(c) || c == '/' || c == '>')
        else {
            break;
        };

        let name_end = name_start + name_len;

        let Some(close) = html[name_end..].find('>').map(|offset| name_end + offset) else {
            break;
        };

        let attributes = &html[name_end..close];
        let name = &html[name_start..name_end];

        let kept = ATTRIBUTE.replace_all(attributes, |captures: &Captures<'_>| {
            if is_remote_image_attribute(name, &captures["name"], &captures["value"]) {
                *has_remote_images = true;

                String::new()
            } else {
                captures[0].to_owned()
            }
        });

        if kept != attributes {
            result.push_str(&html[copied..name_end]);
            result.push_str(&kept);
            copied = close;
        }

        from = close + 1;
    }

    if copied == 0 {
        return Cow::Borrowed(html);
    }

    result.push_str(&html[copied..]);
    Cow::Owned(result)
}

/// Removes every remote image reference from a message and reports whether
/// there was anything to remove.
#[must_use]
pub fn block_remote_images(html: &str) -> RemoteImageScan<'_> {
    let mut has_remote_images = false;
    let markup = strip_attributes(html, &mut has_remote_images);

    // Covers both `style` attributes and `<style>` blocks, which reach remote
    // images through `background-image` rather than through an attribute.
    let mut has_remote_styles = false;

    let styled = CSS_URL.replace_all(&markup, |captures: &Captures<'_>| {
        let url = ["double", "single", "bare"]
            .iter()
            .find_map(|name| captures.name(name))
            .map_or("", |url| url.as_str());

        if is_remote_url(url) {
            has_remote_styles = true;

            "url(about:blank)".to_owned()
        } else {
            captures[0].to_owned()
        }
    });

    let html = if has_remote_styles {
        Cow::Owned(styled.into_owned())
    } else {
        drop(styled);
        markup
    };

    RemoteImageScan {
        has_remote_images: has_remote_images || has_remote_styles,
        html,
    }
}

/// Whether the reader should be offered to show a message's images.
#[must_use]
pub fn contains_remote_images(html: Option<&str>) -> bool {
    html.is_some_and(|html| block_remote_images(html).has_remote_images)
}
