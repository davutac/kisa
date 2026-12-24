//! Email signatures: cleaning up what the user typed, and compiling it to what is sent.

mod compile;
mod copy;
mod image;
mod snapshot;
mod url;

use kisa_contracts::{
    DraftKind, EmailSignature, FreeformSignature, MAX_SIGNATURE_ITEMS, SignatureImage,
    SignatureItem, SignatureItemKind, SignatureLayout, StructuredSignature,
};
use kisa_text::whitespace::trim;

pub use self::compile::{compile_signature, compile_signature_with_image};
pub use self::copy::copy_signature_for_account;
pub use self::image::signature_image_size;
pub use self::snapshot::{replace_signature_image_source, signature_snapshot, stitch_signature};
pub use self::url::normalize_signature_url;

/// Reads the JSON of an `account_settings` row, ready to use.
pub fn stored_signature(json: &str) -> EmailSignature {
    normalize_signature(EmailSignature::from_stored_json(json))
}

/// Trims every field, drops what cannot be shown (blank rows, links that are not web addresses)
/// and turns a signature with nothing left into the empty one.
pub fn normalize_signature(signature: EmailSignature) -> EmailSignature {
    let normalized = match signature {
        EmailSignature::Freeform(signature) => EmailSignature::Freeform(FreeformSignature {
            html: trim(&signature.html).to_owned(),
            text: unix_line_endings(&signature.text),
            ..signature
        }),
        EmailSignature::Structured(signature) => {
            EmailSignature::Structured(normalize_structured(signature))
        }
    };

    if is_signature_empty(&normalized) {
        EmailSignature::default()
    } else {
        normalized
    }
}

fn normalize_structured(signature: StructuredSignature) -> StructuredSignature {
    StructuredSignature {
        accent_color: signature
            .accent_color
            .filter(|color| is_accent_color(color))
            .map(|color| color.to_ascii_lowercase()),
        company: trim(&signature.company).to_owned(),
        company_url: signature
            .company_url
            .as_deref()
            .and_then(normalize_signature_url),
        image: signature.image.map(|image| SignatureImage {
            alt: trim(&image.alt).to_owned(),
            href: image.href.as_deref().and_then(normalize_signature_url),
            ..image
        }),
        include_on_replies: signature.include_on_replies,
        items: signature
            .items
            .iter()
            .filter_map(normalize_item)
            .take(MAX_SIGNATURE_ITEMS)
            .collect(),
        layout: signature.layout,
        name: trim(&signature.name).to_owned(),
        note: trim(&unix_line_endings(&signature.note)).to_owned(),
        role: trim(&signature.role).to_owned(),
    }
}

/// `None` for a row that would show nothing.
fn normalize_item(item: &SignatureItem) -> Option<SignatureItem> {
    let label = trim(&item.label);
    let value = trim(&item.value);
    let (label, value) = match item.kind {
        SignatureItemKind::Link => (label, normalize_signature_url(value)?),
        // Text has no label of its own; one typed there becomes the text.
        SignatureItemKind::Text if value.is_empty() => ("", label.to_owned()),
        SignatureItemKind::Text => ("", value.to_owned()),
        SignatureItemKind::Email | SignatureItemKind::Phone => (label, value.to_owned()),
    };

    (!value.is_empty()).then(|| SignatureItem {
        id: item.id.clone(),
        kind: item.kind,
        label: label.to_owned(),
        value,
    })
}

fn unix_line_endings(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// `#rrggbb`, in either case.
pub fn is_accent_color(value: &str) -> bool {
    value.strip_prefix('#').is_some_and(|digits| {
        digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit())
    })
}

/// Whether a signature shows nothing. The minimal layout leaves the image out, so an image alone
/// is nothing there.
pub fn is_signature_empty(signature: &EmailSignature) -> bool {
    let is_blank = |text: &str| trim(text).is_empty();

    match signature {
        EmailSignature::Freeform(signature) => {
            is_blank(&signature.text) || is_blank(&signature.html)
        }
        EmailSignature::Structured(signature) => {
            shown_image(signature).is_none()
                && [
                    &signature.name,
                    &signature.role,
                    &signature.company,
                    &signature.note,
                ]
                .into_iter()
                .all(|field| is_blank(field))
                && signature
                    .items
                    .iter()
                    .all(|item| normalize_item(item).is_none())
        }
    }
}

fn shown_image(signature: &StructuredSignature) -> Option<&SignatureImage> {
    signature
        .image
        .as_ref()
        .filter(|_| signature.layout != SignatureLayout::Minimal)
}

pub fn should_include_signature(signature: &EmailSignature, kind: DraftKind) -> bool {
    let include_on_replies = match signature {
        EmailSignature::Freeform(signature) => signature.include_on_replies,
        EmailSignature::Structured(signature) => signature.include_on_replies,
    };

    !is_signature_empty(signature) && (kind == DraftKind::New || include_on_replies)
}

/// One line about a signature for the settings list.
pub fn describe_signature(signature: &EmailSignature) -> String {
    const CONFIGURED: &str = "Configured";

    if is_signature_empty(signature) {
        return "Not set".to_owned();
    }

    let signature = match signature {
        EmailSignature::Freeform(signature) => {
            return signature
                .text
                .split('\n')
                .map(trim)
                .find(|line| !line.is_empty())
                .unwrap_or(CONFIGURED)
                .to_owned();
        }
        EmailSignature::Structured(signature) => signature,
    };
    let parts: Vec<&str> = [&signature.name, &signature.role, &signature.company]
        .into_iter()
        .map(|part| trim(part))
        .filter(|part| !part.is_empty())
        .take(2)
        .collect();

    if !parts.is_empty() {
        return parts.join(" · ");
    }

    match (signature.items.first(), &signature.image) {
        (Some(item), _) => {
            let label = trim(&item.label);
            let shown = if label.is_empty() {
                trim(&item.value)
            } else {
                label
            };

            shown.to_owned()
        }
        (None, Some(_)) => "Image signature".to_owned(),
        (None, None) => CONFIGURED.to_owned(),
    }
}
