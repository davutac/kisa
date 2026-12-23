//! How attachments are shown and how large an inline image may be.

use kisa_contracts::PreviewKind;
use kisa_text::whitespace;

/// These are also the budgets a received message's images are shown within, so that a sent image
/// still shows when the message is opened again.
pub const MAX_INLINE_IMAGE_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_INLINE_MESSAGE_BYTES: u64 = 8 * 1024 * 1024;

const IMAGE_EXTENSIONS: [&str; 13] = [
    "avif", "bmp", "gif", "heic", "heif", "ico", "jpeg", "jpg", "png", "svg", "tif", "tiff", "webp",
];

/// Whether an image can be sent inside the text rather than beside it.
pub fn is_outgoing_inline_image(media_type: &str) -> bool {
    matches!(
        normalized(media_type).as_str(),
        "image/gif" | "image/jpeg" | "image/png" | "image/webp"
    )
}

/// How the preview window can show an attachment, if it can.
pub fn attachment_preview_kind(filename: &str, media_type: &str) -> Option<PreviewKind> {
    let media_type = normalized(media_type);
    let extension = extension(filename).map(|found| found.to_ascii_lowercase());
    let extension = extension.as_deref();

    if media_type == "application/pdf" || extension == Some("pdf") {
        return Some(PreviewKind::Pdf);
    }

    let is_image = media_type.starts_with("image/")
        || extension.is_some_and(|found| IMAGE_EXTENSIONS.contains(&found));

    is_image.then_some(PreviewKind::Image)
}

/// The short type shown beside an attachment's name. The extension decides first, because it is
/// what decides how the operating system opens the file; the media type is only the sender's
/// claim, and labelling `invoice.scr` as CSV because it was declared `text/csv` would hide what
/// it is.
pub fn attachment_type_label(filename: &str, media_type: &str) -> String {
    if let Some(extension) = extension(filename) {
        return extension.to_ascii_uppercase();
    }

    let media_type = normalized(media_type);
    let label = match media_type.as_str() {
        "application/gzip" => "GZIP",
        "application/msword" => "DOC",
        "application/pdf" => "PDF",
        "application/vnd.ms-excel" => "XLS",
        "application/vnd.ms-powerpoint" => "PPT",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation" => "PPTX",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => "XLSX",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => "DOCX",
        "application/x-7z-compressed" => "7Z",
        "application/x-rar-compressed" => "RAR",
        "application/zip" => "ZIP",
        "image/jpeg" => "JPEG",
        "image/svg+xml" => "SVG",
        "text/csv" => "CSV",
        "text/plain" => "TXT",
        other => match other.split('/').next().unwrap_or_default() {
            "audio" => "AUDIO",
            "font" => "FONT",
            "image" => "IMAGE",
            "message" => "EMAIL",
            "text" => "TEXT",
            "video" => "VIDEO",
            _ => "FILE",
        },
    };

    label.to_owned()
}

/// The size of a file in the preview window.
pub fn attachment_preview_size(bytes: u64) -> String {
    match bytes {
        0..1000 => format!("{bytes} B"),
        1000..1_000_000 => format!("{} KB", one_decimal(bytes as f64 / 1000.0)),
        _ => megabytes(bytes),
    }
}

fn megabytes(bytes: u64) -> String {
    format!("{} MB", one_decimal(bytes as f64 / 1_000_000.0))
}

/// `value.toFixed(1)`. Rust rounds an exact half to the even digit and JavaScript rounds it up;
/// only values ending in .25 and .75 can be one.
fn one_decimal(value: f64) -> String {
    let is_half = (value * 4.0).fract() == 0.0;

    format!("{:.1}", if is_half { value + 0.01 } else { value })
}

/// `\.([a-z\d]{1,8})$`, ignoring case.
fn extension(filename: &str) -> Option<&str> {
    let (_, extension) = filename.rsplit_once('.')?;

    ((1..=8).contains(&extension.len())
        && extension.bytes().all(|byte| byte.is_ascii_alphanumeric()))
    .then_some(extension)
}

fn normalized(media_type: &str) -> String {
    let essence = media_type.split(';').next().unwrap_or_default();

    whitespace::trim(essence).to_lowercase()
}
