//! Label colours are Kisa's own: neither IMAP nor Gmail's extensions carry them. A label stores
//! only its background; the text colour follows from it, so every label stays readable.

use kisa_contracts::{LabelBackground, LabelColor};
use kisa_text::whitespace;

/// The luminance at which black and white contrast equally. One of them always reaches 4.5:1.
const EQUAL_CONTRAST: f64 = 0.179;
const LIGHTNESS_TIERS: [f64; 4] = [0.34, 0.44, 0.72, 0.82];

/// A background with the text colour that reads best on it.
pub fn label_color(background: &LabelBackground) -> LabelColor {
    let text = if relative_luminance(background) > EQUAL_CONTRAST {
        "#000000"
    } else {
        "#ffffff"
    };

    LabelColor {
        background: background.as_str().to_owned(),
        text: text.to_owned(),
    }
}

/// A colour that looks picked at random but follows from the label's name, whatever its case, so
/// a label that several accounts share gets one colour and All Accounts can show it.
pub fn seeded_label_color(name: &str) -> LabelBackground {
    let name = whitespace::trim(name).to_lowercase();
    // 32-bit FNV-1a over code points.
    let seed = name.chars().fold(0x811c_9dc5_u32, |hash, character| {
        (hash ^ u32::from(character)).wrapping_mul(0x0100_0193)
    });

    from_seed(seed)
}

/// The colour field's shuffle button.
pub fn random_label_color() -> LabelBackground {
    // A system without randomness still gets a colour.
    from_seed(getrandom::u32().unwrap_or_default())
}

fn from_seed(seed: u32) -> LabelBackground {
    let saturation = 0.55 + f64::from((seed >> 9) % 26) / 100.0;
    let lightness = LIGHTNESS_TIERS[(seed >> 17) as usize % LIGHTNESS_TIERS.len()];
    let color = hsl_to_hex(f64::from(seed % 360), saturation, lightness);

    LabelBackground::new(color).expect("two hex digits for each of three channels")
}

fn hsl_to_hex(hue: f64, saturation: f64, lightness: f64) -> String {
    let amount = saturation * lightness.min(1.0 - lightness);
    let channel = |offset: f64| {
        let k = (offset + hue / 30.0) % 12.0;
        let value = lightness - amount * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0);

        (value * 255.0).round() as u8
    };

    format!(
        "#{:02x}{:02x}{:02x}",
        channel(0.0),
        channel(8.0),
        channel(4.0)
    )
}

fn relative_luminance(color: &LabelBackground) -> f64 {
    let channel = |start: usize| {
        let digits = &color.as_str()[start..start + 2];
        let value = f64::from(u8::from_str_radix(digits, 16).unwrap_or_default()) / 255.0;

        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };

    0.2126 * channel(1) + 0.7152 * channel(3) + 0.0722 * channel(5)
}
