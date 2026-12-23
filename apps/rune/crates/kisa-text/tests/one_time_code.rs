//! The text-level half of the TypeScript app's `mail-code` tests. The rest drive the store and the
//! engine, and belong to the crates that own those.

use kisa_text::body_code::{find_body_code, read_body_code};
use kisa_text::html_text::to_index_text;
use kisa_text::otp::{read_otp_token, retain_valid_otp_headers};
use kisa_text::utf16;

fn token(code: &str) -> String {
    format!(r#""{code}"; origin="https://example.com""#)
}

fn read_token(value: &str) -> Option<String> {
    read_otp_token([("OtP-ToKeN", value)]).map(|code| code.expose().to_owned())
}

/// The offset of `code` as the store keeps it, so a byte offset would fail these tests.
fn index_of(text: &str, code: &str) -> Option<usize> {
    text.find(code).map(|index| utf16::offset_of(text, index))
}

fn detect_html_code(html: &str) -> Option<usize> {
    find_body_code("Sign in", &to_index_text(html), Some(html))
}

#[track_caller]
fn assert_recognized(subject: &str, body: &str, code: &str) {
    let offset = find_body_code(subject, body, None);

    assert_eq!(offset, index_of(body, code), "{subject}");
    assert_eq!(
        read_body_code(body, offset.expect("a code")).map(|code| code.expose().to_owned()),
        Some(code.to_owned())
    );
}

#[test]
fn uses_only_one_structured_header_with_a_canonical_https_origin() {
    assert_eq!(
        read_token(r#""00A-1b"; origin="https://example.com"; other=?1"#).as_deref(),
        Some("00A-1b")
    );

    for invalid in [
        r#""123456""#.to_owned(),
        r#""=?UTF-8?Q?123456?="; origin="https://example.com""#.to_owned(),
        r#"123456; origin="https://example.com""#.to_owned(),
        r#""123456"; origin="http://example.com""#.to_owned(),
        r#""123456"; origin="https://example.com/path""#.to_owned(),
        r#""123456"; origin="https://EXAMPLE.com""#.to_owned(),
        r#""123456"; origin="https://example.com:443""#.to_owned(),
        r#""123456"; origin="https://user@example.com""#.to_owned(),
        r#""123456"; origin=token"#.to_owned(),
        token(""),
        token(&"a".repeat(65)),
        token("abc;xyz"),
        format!(r#"{}, "654321""#, token("123456")),
    ] {
        assert_eq!(read_token(&invalid), None, "{invalid}");
    }

    let (first, second) = (token("123456"), token("654321"));
    assert_eq!(read_otp_token([("X-OTP", first.as_str())]), None);
    assert_eq!(
        read_otp_token([("OTP-Token", first.as_str()), ("otp-token", &second)]),
        None
    );
}

#[test]
fn stores_no_otp_field_that_is_not_the_only_valid_one() {
    let field = |header: &(&'static str, String)| -> (&'static str, String) { header.clone() };
    let subject = ("Subject", "Hello".to_owned());
    let valid = ("OTP-Token", token("123456"));
    let malformed = ("otp-token", "invalid".to_owned());

    for (received, stored) in [
        (vec![subject.clone(), valid.clone()], 2),
        (vec![subject.clone(), malformed], 1),
        (vec![subject.clone(), valid.clone(), valid.clone()], 1),
        (vec![subject.clone()], 1),
    ] {
        let mut headers: Vec<_> = received.iter().map(field).collect();
        retain_valid_otp_headers(&mut headers, |(name, value)| (name, value));

        assert_eq!(headers, received[..stored]);
    }
}

#[test]
fn recognizes_verification_language() {
    for (subject, body, code) in [
        ("Your sign-in code", "Enter 002347 to continue.", "002347"),
        ("Welcome", "Your verification code is: 002347.", "002347"),
        ("Welcome", "002347 is your login code.", "002347"),
        ("Sign in", "Device 987654. Security code: 002347.", "002347"),
        (
            "Welcome",
            "Postal code 987654. Login code: 002347.",
            "002347",
        ),
        (
            "Welcome",
            "Your OTP is 002347. It expires in 10 minutes.",
            "002347",
        ),
        ("Giriş", "Merhaba\n\n002347\n\nSüre: 5 dakika", "002347"),
        ("الدخول", "رمز الدخول\n٠١٢٣٤٥\n", "٠١٢٣٤٥"),
        (
            "認証 ０４２８１７",
            "番号は ０４２８１７ です。",
            "０４２８１７",
        ),
        ("Bestätigung 072314", "Nutze 072314 zum Anmelden.", "072314"),
    ] {
        assert_recognized(subject, body, code);
    }
}

#[test]
fn recognizes_a_code_without_a_language_hint() {
    for (subject, body, code) in [
        ("Fjordrad · ०१२३४५", "इसे दर्ज करें: ०१२३४५।", "०१२३४५"),
        (
            "Välkommen",
            "Ange följande nummer\n\n005872\n\nGäller i tio minuter.",
            "005872",
        ),
        (
            "Είσοδος",
            "Πληκτρολογήστε\r\n002315\r\nΜην το κοινοποιήσετε.",
            "002315",
        ),
    ] {
        assert_recognized(subject, body, code);
    }
}

#[test]
fn stores_the_offset_in_utf16_units() {
    assert_eq!(
        find_body_code("🔑 OTP", "🔑 é\n012378", None),
        Some("🔑 é\n".encode_utf16().count())
    );
}

#[test]
fn uses_the_visible_layout_when_no_sign_in_words_are_recognized() {
    for html in [
        "<p>Confirmez votre identité</p><h2>042817</h2><p>Valable dix minutes.</p>",
        "请输入<br>042817<br>请勿与他人分享",
        r#"<p>Accedi</p><span style="letter-spacing: 6px">042817</span>"#,
        "<p>Masukkan <code>042817</code></p>",
    ] {
        let text = to_index_text(html);

        assert_eq!(
            find_body_code("Fjordrad", &text, Some(html)),
            index_of(&text, "042817"),
            "{html}"
        );
    }
}

#[test]
fn does_not_mistake_source_whitespace_quoted_history_or_competing_numbers_for_layout_evidence() {
    for html in [
        "<p>Artikel\n042817\nist verfügbar.</p>",
        "<p>Artikel</p><span hidden>042817</span><p>Verfügbar</p>",
        "<p>Artikel</p><blockquote><code>042817</code></blockquote><p>Verfügbar</p>",
        "<p>Artikel</p><code>042817</code><p>931256</p>",
        "<p>Artikel</p><p>€ 042817</p><p>Verfügbar</p>",
        "<p>Artikel</p><p><a href='https://example.com'>042817</a></p><p>Verfügbar</p>",
    ] {
        assert_eq!(
            find_body_code("Fjordrad", &to_index_text(html), Some(html)),
            None,
            "{html}"
        );
    }
}

#[test]
fn uses_visible_text_regardless_of_styling_and_ignores_links_quotes_and_hidden_content() {
    for html in [
        "<p>Enter <span>042817</span> to continue.</p>",
        "<p>Confirmer</p><div><span>042817</span></div>",
        "登入<br>042817<br>謝謝",
        r#"<table><tr><td style="font-size: 32px">042817</td></tr></table>"#,
        "<p>確認</p><h2>04&#50;817</h2>",
    ] {
        let offset = detect_html_code(html);

        assert!(offset.is_some(), "{html}");
        assert_eq!(offset, index_of(&to_index_text(html), "042817"), "{html}");
    }

    for html in [
        r#"<div style="display: none"><h1>042817</h1></div>"#,
        r#"<div aria-hidden="true"><p>042817</p></div>"#,
        r#"<div class="gmail_quote"><p>042817</p></div>"#,
        "<blockquote><strong>042817</strong></blockquote>",
        r#"<a href="https://example.com"><b>042817</b></a>"#,
        "<p>042817</p><p>921356</p>",
        "<p>Hi</p><script>042817</script><!-- <p>042817</p> -->",
    ] {
        assert_eq!(detect_html_code(html), None, "{html}");
    }
}

#[test]
fn rejects_ambiguous_numbers_receipts_urls_quoted_history_and_overlong_messages() {
    let overlong = format!("042817\n{}", "x".repeat(2000));

    for (subject, body) in [
        ("Order confirmation", "Your order number is 042817"),
        ("Order number", "042817"),
        ("Discount code", "Use 042817 to save today."),
        ("Sign in", "Verification code: 042817. Login code: 123456."),
        ("Sign in", "https://example.com/pay/042817"),
        ("Sign in", "€ 042817"),
        ("Sign in", "> Verification code: 042817"),
        ("Invoice #042817", "Invoice #042817"),
        ("042817", "https://example.com/pay/042817"),
        ("042817", "€ 042817"),
        ("Tickets", "Reference 042817 for your booking."),
        ("912345", "042817"),
        ("Login", "123456\n987654"),
        ("Login", "123456789012345"),
        ("Login", "20261217"),
        ("Login", "2026-12-17"),
        ("Login", "1234"),
        ("042817", "> 042817"),
        ("Login", overlong.as_str()),
    ] {
        assert_eq!(find_body_code(subject, body, None), None, "{subject}");
    }
}

#[test]
fn does_not_promote_a_styled_order_number_or_a_hidden_keyword_to_a_code() {
    for html in [
        "<p>Order number</p><h2>456789</h2>",
        "<p>Order <span>042817</span></p>",
        "<p>Order number 456789. Sign in to track it.</p>",
        "<div hidden>Verification code</div><b>456789</b>",
        "<blockquote>Login code</blockquote><p>456789</p>",
    ] {
        assert_eq!(
            find_body_code("Your order number", &to_index_text(html), Some(html)),
            None,
            "{html}"
        );
    }
}

#[test]
fn keeps_a_code_out_of_debug_output() {
    let code = read_body_code("Login code: 012345", 12).expect("a code");

    assert_eq!(code.expose(), "012345");
    assert!(!format!("{code:?}").contains("012345"));
}
