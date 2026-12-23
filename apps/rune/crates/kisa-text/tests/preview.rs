use kisa_text::preview::to_snippet;

#[test]
fn a_snippet_is_two_hundred_utf16_units_and_never_half_a_character() {
    assert_eq!(to_snippet(" one\u{FEFF}\n two "), "one two");
    assert_eq!(
        to_snippet(&format!("a{}", "😀".repeat(150))),
        format!("a{}", "😀".repeat(99))
    );
}
