//! Files to preview. The PDFs are written here the way the demo mailbox writes
//! its own (`main/demo/demo-attachments.ts`), so that the first one is the file
//! of the reference picture.

use kisa_contracts::{AttachmentPreview, PreviewKind};
use std::fmt::Write;

fn file(filename: &str, kind: PreviewKind, media_type: &str, bytes: &[u8]) -> AttachmentPreview {
    AttachmentPreview {
        bytes: bytes.into(),
        filename: filename.to_owned(),
        kind,
        media_type: media_type.to_owned(),
    }
}

pub fn picture() -> AttachmentPreview {
    let bytes = include_bytes!("../../src/startup/icon.png");
    file("icon.png", PreviewKind::Image, "image/png", bytes)
}

pub fn broken_picture() -> AttachmentPreview {
    file("broken.png", PreviewKind::Image, "image/png", b"no picture")
}

pub fn brand_pdf() -> AttachmentPreview {
    let page = page(
        "Harbor Coffee Roasters",
        &[
            "Brand direction, round two",
            "1. Wordmark and cup mark",
            "2. Palette: harbor blue, clay, oat, moss",
            "3. Packaging grid for five roasts",
            "4. Signage and menu boards",
        ],
    );
    pdf("Harbor-Coffee-Brand-v2.pdf", &[page])
}

pub fn long_pdf() -> AttachmentPreview {
    let pages: Vec<String> = (1..=12)
        .map(|number| page(&format!("Page {number}"), &["One of twelve"]))
        .collect();
    pdf("Twelve-pages.pdf", &pages)
}

pub fn broken_pdf() -> AttachmentPreview {
    file("broken.pdf", PreviewKind::Pdf, "application/pdf", b"no PDF")
}

/// A heading and lines of ASCII text under it.
fn page(heading: &str, lines: &[&str]) -> String {
    let mut content = format!("BT\n/F1 22 Tf\n72 760 Td\n({heading}) Tj\n/F1 11 Tf\n0 -14 Td\n");
    for line in lines {
        let _ = writeln!(content, "0 -20 Td\n({line}) Tj");
    }
    content + "ET"
}

fn pdf(filename: &str, pages: &[String]) -> AttachmentPreview {
    let font = 3 + pages.len() * 2;
    let kids: Vec<String> = (0..pages.len())
        .map(|index| format!("{} 0 R", 3 + index * 2))
        .collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!(
            "<< /Type /Pages /Kids [{}] /Count {} >>",
            kids.join(" "),
            pages.len()
        ),
    ];
    for (index, content) in pages.iter().enumerate() {
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents {} 0 R /Resources << /Font << /F1 {font} 0 R >> >> >>",
            4 + index * 2
        ));
        objects.push(format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ));
    }
    objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned());

    let mut document = "%PDF-1.4\n".to_owned();
    let mut offsets = String::new();
    for (index, object) in objects.iter().enumerate() {
        let _ = writeln!(offsets, "{:010} 00000 n ", document.len());
        let _ = writeln!(document, "{} 0 obj\n{object}\nendobj", index + 1);
    }
    let (start, size) = (document.len(), objects.len() + 1);
    let _ = writeln!(
        document,
        "xref\n0 {size}\n0000000000 65535 f \n{offsets}trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF"
    );
    file(
        filename,
        PreviewKind::Pdf,
        "application/pdf",
        document.as_bytes(),
    )
}
