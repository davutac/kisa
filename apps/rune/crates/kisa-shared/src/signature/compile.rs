//! A signature as the HTML and text that are sent. Mail clients understand little CSS, so the HTML
//! is a table with every style inline.

use kisa_contracts::{
    EmailSignature, HtmlAndText, SignatureImage, SignatureImageFrame, SignatureItem,
    SignatureItemKind, SignatureLayout, StructuredSignature,
};
use kisa_text::whitespace::trim_end;

use super::url::url_label;
use super::{is_signature_empty, normalize_signature, shown_image};

const FONT_STACK: &str =
    "-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,Helvetica,Arial,sans-serif";
const MUTED: &str = "#6b7280";
const DIVIDER: &str = "#d4d4d8";
const SEPARATOR: &str = r#"<span style="color:#a1a1aa;padding:0 5px;">&middot;</span>"#;

/// The line that tells mail clients where a signature starts.
const TEXT_MARK: &str = "-- ";

/// The signature as sent. Its image refers to a part of the same message.
pub fn compile_signature(signature: &EmailSignature) -> HtmlAndText {
    compile(signature, None)
}

/// The signature as shown in Kisa, with its image taken from `source`.
pub fn compile_signature_with_image(signature: &EmailSignature, source: &str) -> HtmlAndText {
    compile(signature, Some(source))
}

fn compile(signature: &EmailSignature, image_source: Option<&str>) -> HtmlAndText {
    let signature = normalize_signature(signature.clone());

    if is_signature_empty(&signature) {
        return HtmlAndText {
            html: String::new(),
            text: String::new(),
        };
    }

    let (html, text) = match signature {
        EmailSignature::Freeform(signature) => {
            let text = trim_end(&signature.text);
            let text = if text.starts_with(TEXT_MARK) {
                text.to_owned()
            } else {
                format!("{TEXT_MARK}\n{text}")
            };

            (signature.html, text)
        }
        EmailSignature::Structured(signature) => (
            structured_html(&signature, image_source),
            structured_text(&signature),
        ),
    };

    HtmlAndText {
        html: format!(r#"<div data-kisa-signature="true" style="margin-top:16px;">{html}</div>"#),
        text,
    }
}

// What follows gets a normalized signature: fields are trimmed, links are canonical and no row is
// blank.

fn structured_html(signature: &StructuredSignature, image_source: Option<&str>) -> String {
    let divider = signature.accent_color.as_deref().unwrap_or(DIVIDER);
    let details = details_html(signature);
    let image = shown_image(signature).map(|image| {
        let fallback_alt = [&signature.name, &signature.company]
            .into_iter()
            .find(|name| !name.is_empty())
            .map_or("Signature", String::as_str);
        let sent = format!("cid:{}", AsRef::<str>::as_ref(&image.content_id));

        image_html(image, fallback_alt, image_source.unwrap_or(&sent))
    });
    let wide = "max-width:480px;";

    match (signature.layout, image) {
        (SignatureLayout::Minimal, _) => table(
            wide,
            &format!(
                r#"<tr><td style="border-top:1px solid {divider};padding:10px 0 0 0;">{details}</td></tr>"#
            ),
        ),
        (SignatureLayout::Stacked, image) => {
            let below = if details.is_empty() { "0" } else { "10px" };
            let image = image.map_or_else(String::new, |image| {
                format!(r#"<tr><td style="padding:0 0 {below} 0;">{image}</td></tr>"#)
            });
            let details = if details.is_empty() {
                String::new()
            } else {
                format!(r#"<tr><td style="padding:0;">{details}</td></tr>"#)
            };

            table(wide, &format!("{image}{details}"))
        }
        (SignatureLayout::Split, None) => table(
            wide,
            &format!(
                r#"<tr><td style="border-left:2px solid {divider};padding:0 0 0 12px;">{details}</td></tr>"#
            ),
        ),
        (SignatureLayout::Split, Some(image)) if details.is_empty() => table(
            "",
            &format!(r#"<tr><td style="padding:0;">{image}</td></tr>"#),
        ),
        (SignatureLayout::Split, Some(image)) => table(
            wide,
            &format!(
                r#"<tr><td valign="top" style="padding:0 14px 0 0;vertical-align:top;">{image}</td><td valign="top" style="border-left:2px solid {divider};padding:0 0 0 14px;vertical-align:top;">{details}</td></tr>"#
            ),
        ),
    }
}

fn table(style: &str, rows: &str) -> String {
    format!(
        r#"<table role="presentation" cellpadding="0" cellspacing="0" border="0" style="border-collapse:collapse;font-family:{FONT_STACK};{style}">{rows}</table>"#
    )
}

fn details_html(signature: &StructuredSignature) -> String {
    let mut rows = String::new();
    let above = |rows: &str, margin: &'static str| if rows.is_empty() { "" } else { margin };

    if !signature.name.is_empty() {
        rows.push_str(&format!(
            r#"<div style="font-size:14px;font-weight:600;line-height:1.35;">{}</div>"#,
            escape_html(&signature.name)
        ));
    }

    let subtitle = subtitle_html(signature);

    if !subtitle.is_empty() {
        let margin = above(&rows, "margin-top:2px;");
        rows.push_str(&format!(
            r#"<div style="font-size:13px;line-height:1.4;color:{MUTED};{margin}">{subtitle}</div>"#
        ));
    }

    if !signature.items.is_empty() {
        let margin = above(&rows, "margin-top:6px;");
        let items: Vec<String> = signature
            .items
            .iter()
            .map(|item| item_html(item, signature.accent_color.as_deref()))
            .collect();
        rows.push_str(&format!(
            r#"<div style="font-size:12.5px;line-height:1.6;{margin}">{}</div>"#,
            items.join(SEPARATOR)
        ));
    }

    if !signature.note.is_empty() {
        let margin = above(&rows, "margin-top:6px;");
        rows.push_str(&format!(
            r#"<div style="font-size:12px;line-height:1.45;color:{MUTED};{margin}">{}</div>"#,
            escape_html(&signature.note).replace('\n', "<br>")
        ));
    }

    rows
}

fn subtitle_html(signature: &StructuredSignature) -> String {
    let role = escape_html(&signature.role);
    let company = escape_html(&signature.company);
    let company = match &signature.company_url {
        Some(url) if !company.is_empty() => {
            let color = signature.accent_color.as_deref().unwrap_or("inherit");

            format!(
                r#"<a href="{}" style="color:{color};text-decoration:none;">{company}</a>"#,
                escape_html(url)
            )
        }
        _ => company,
    };
    let between = if role.is_empty() || company.is_empty() {
        ""
    } else {
        " &middot; "
    };

    format!("{role}{between}{company}")
}

fn item_html(item: &SignatureItem, accent_color: Option<&str>) -> String {
    let label = |fallback: &str| {
        escape_html(if item.label.is_empty() {
            fallback
        } else {
            &item.label
        })
    };
    let link = |href: &str, label: String| {
        let color = accent_color.map_or_else(String::new, |color| format!("color:{color};"));

        format!(
            r#"<a href="{}" style="{color}text-decoration:none;white-space:nowrap;">{label}</a>"#,
            escape_html(href)
        )
    };
    let plain = |label: String| {
        format!(r#"<span style="color:{MUTED};white-space:nowrap;">{label}</span>"#)
    };

    match item.kind {
        SignatureItemKind::Link => link(&item.value, label(&url_label(&item.value))),
        SignatureItemKind::Email => link(
            &format!("mailto:{}", encode_address(&item.value)),
            label(&item.value),
        ),
        SignatureItemKind::Phone => match phone_href(&item.value) {
            Some(href) => format!(
                r#"<a href="{href}" style="color:{MUTED};text-decoration:none;white-space:nowrap;">{}</a>"#,
                label(&item.value)
            ),
            None => plain(label(&item.value)),
        },
        SignatureItemKind::Text => plain(escape_html(&item.value)),
    }
}

/// `None` for something too short to dial.
fn phone_href(phone: &str) -> Option<String> {
    let digits: String = phone
        .chars()
        .filter(|character| character.is_ascii_digit() || *character == '+')
        .collect();

    (digits.len() >= 3).then(|| format!("tel:{digits}"))
}

/// `encodeURIComponent`, but for the `@`.
fn encode_address(address: &str) -> String {
    let mut encoded = String::with_capacity(address.len());

    for byte in address.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()@".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }

    encoded
}

fn image_html(image: &SignatureImage, fallback_alt: &str, source: &str) -> String {
    let alt = if image.alt.is_empty() {
        fallback_alt
    } else {
        &image.alt
    };
    let corners = match image.frame {
        SignatureImageFrame::Circle => "border-radius:9999px;object-fit:cover;",
        SignatureImageFrame::Rounded => "border-radius:10px;object-fit:cover;",
        SignatureImageFrame::Logo => "",
    };
    let (width, height) = (image.width, image.height);
    let tag = format!(
        r#"<img src="{}" alt="{}" width="{width}" height="{height}" style="display:block;border:0;outline:none;text-decoration:none;width:{width}px;height:{height}px;{corners}" />"#,
        escape_html(source),
        escape_html(alt)
    );

    match &image.href {
        Some(href) => format!(
            r#"<a href="{}" style="text-decoration:none;border:0;display:inline-block;">{tag}</a>"#,
            escape_html(href)
        ),
        None => tag,
    }
}

fn structured_text(signature: &StructuredSignature) -> String {
    let subtitle = joined([&signature.role, &signature.company].map(String::as_str));
    let items: Vec<String> = signature.items.iter().map(item_text).collect();
    let items = joined(items.iter().map(String::as_str));
    let mut lines: Vec<&str> = [&signature.name, &subtitle, &items, &signature.note]
        .into_iter()
        .map(String::as_str)
        .filter(|line| !line.is_empty())
        .collect();

    if lines.is_empty()
        && let Some(image) = &signature.image
        && !image.alt.is_empty()
    {
        lines.push(&image.alt);
    }

    if lines.is_empty() {
        String::new()
    } else {
        format!("{TEXT_MARK}\n{}", lines.join("\n"))
    }
}

fn joined<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    parts
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

fn item_text(item: &SignatureItem) -> String {
    let SignatureItem { label, value, .. } = item;

    if label.is_empty() || label == value {
        return value.clone();
    }

    match item.kind {
        SignatureItemKind::Link => format!("{label} ({value})"),
        _ => format!("{label}: {value}"),
    }
}

pub(super) fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
