use kisa_text::filename::sanitize_attachment_filename;

#[test]
fn removes_path_traversal_and_reserved_filename_forms() {
    for (written, saved) in [
        ("../../private/report.pdf", "report.pdf"),
        ("..／private／report?.pdf", "report.pdf"),
        (r"..\private\report.pdf", "report.pdf"),
        ("CON.txt", "_CON.txt"),
        ("lpt1", "_lpt1"),
        ("bad\0name. ", "badname"),
        ("..", "attachment"),
    ] {
        assert_eq!(sanitize_attachment_filename(written), saved);
    }
}

#[test]
fn shows_the_name_save_as_would_write_without_reordering_characters() {
    assert_eq!(
        sanitize_attachment_filename("invoice\u{202E}fdp.scr"),
        "invoicefdp.scr"
    );
}

#[test]
fn an_extension_cannot_be_pushed_out_of_sight() {
    for written in [
        format!("invoice.pdf{}.exe", " ".repeat(120)),
        format!("invoice.pdf{}.exe", "\u{3000}\u{A0}".repeat(60)),
        "invoice.pdf \u{200B}\u{2060}\u{FEFF} .exe".to_owned(),
    ] {
        assert_eq!(sanitize_attachment_filename(&written), "invoice.pdf .exe");
    }
}

#[test]
fn counts_the_length_limit_in_utf16_units_without_splitting_a_character() {
    let cleaned = sanitize_attachment_filename(&format!("a{}", "😀".repeat(100)));

    assert_eq!(cleaned, format!("a{}", "😀".repeat(89)));
}
