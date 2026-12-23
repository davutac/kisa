//! The colours, light and dark.
//!
//! Alphas carry over from CSS unchanged because Rune's host blends in gamma
//! space by default (`App::srgb_blend`). Rune's own `tok::theme` is tuned for
//! linear blending; do not mix the two.

use rune::theme::{srgb_decode, srgb_encode};
use rune::{Color, oklch, oklcha};
use std::sync::LazyLock;

/// One colour scheme. Field names are the CSS custom properties.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub dark: bool,
    pub background: Color,
    pub foreground: Color,
    pub card: Color,
    pub card_foreground: Color,
    pub popover: Color,
    pub popover_foreground: Color,
    pub primary: Color,
    pub primary_foreground: Color,
    pub secondary: Color,
    pub secondary_foreground: Color,
    pub muted: Color,
    pub muted_foreground: Color,
    pub accent: Color,
    pub accent_foreground: Color,
    pub unread: Color,
    pub mail_star: Color,
    pub destructive: Color,
    pub destructive_foreground: Color,
    pub border: Color,
    pub input: Color,
    pub ring: Color,
    pub sidebar: Color,
    pub sidebar_foreground: Color,
    pub sidebar_primary: Color,
    pub sidebar_primary_foreground: Color,
    pub sidebar_accent: Color,
    pub sidebar_accent_foreground: Color,
    pub sidebar_border: Color,
    pub sidebar_ring: Color,
}

impl Theme {
    pub fn light() -> &'static Theme {
        static LIGHT: LazyLock<Theme> = LazyLock::new(light);
        &LIGHT
    }

    pub fn dark() -> &'static Theme {
        static DARK: LazyLock<Theme> = LazyLock::new(dark);
        &DARK
    }

    pub fn of(dark: bool) -> &'static Theme {
        if dark { Self::dark() } else { Self::light() }
    }

    /// `light` in the light scheme, `dark` in the dark one: Tailwind's `dark:`.
    pub fn pick<T>(&self, light: T, dark: T) -> T {
        if self.dark { dark } else { light }
    }
}

/// Tailwind's `/NN` modifier: it multiplies the alpha a colour already has,
/// where [`Color::alpha`] replaces it. Dark `border` and `input` are
/// translucent, so the difference shows.
pub fn pct(color: Color, share: f32) -> Color {
    color.alpha(color.a * share)
}

/// The system's selection colour as it is in the other scheme, for an app whose theme is not the
/// system's: Rune has only the colour of the system's scheme. `macOS` lays the same 30% of the
/// highlight over white in the light scheme and over this grey in the dark one.
pub fn selection_for(system: Color, is_dark: bool, dark: bool) -> Color {
    const DARK_BASE: f32 = 90.0 / 255.0;
    if is_dark == dark || system.a < 1.0 {
        return system;
    }
    let step = 0.7 * (1.0 - DARK_BASE);
    let moved = |c: f32| {
        let c = srgb_encode(c);
        srgb_decode((if dark { c - step } else { c + step }).clamp(0.0, 1.0))
    };
    Color {
        r: moved(system.r),
        g: moved(system.g),
        b: moved(system.b),
        a: system.a,
    }
}

/// Marks selected text as Chromium does: with the system's own colour, thinned
/// so that the text and what lies behind it stay readable.
pub fn selection(system: Color, dark: bool) -> Color {
    if system.a < 1.0 {
        return system;
    }
    if dark {
        return system.alpha(0.8);
    }
    // The same colour as before on white, and see-through elsewhere.
    const SHARE: f32 = 0.6;
    let thin = |c: f32| srgb_decode(((srgb_encode(c) - (1.0 - SHARE)) / SHARE).max(0.0));
    Color {
        r: thin(system.r),
        g: thin(system.g),
        b: thin(system.b),
        a: SHARE,
    }
}

/// Tailwind palette colours the app uses beside its tokens (AI status dots).
pub fn emerald_500() -> Color {
    oklch(0.696, 0.17, 162.48)
}

pub fn amber_500() -> Color {
    oklch(0.769, 0.188, 70.08)
}

fn grey(lightness: f32) -> Color {
    oklch(lightness, 0.0, 0.0)
}

fn light() -> Theme {
    let sidebar = oklch(0.977, 0.002, 260.0);
    let secondary = oklch(0.928, 0.003, 260.0);
    let ring = grey(0.49);

    Theme {
        dark: false,
        background: sidebar,
        foreground: grey(0.145),
        card: grey(1.0),
        card_foreground: grey(0.145),
        popover: grey(1.0),
        popover_foreground: grey(0.145),
        primary: grey(0.205),
        primary_foreground: grey(0.985),
        secondary,
        secondary_foreground: grey(0.205),
        muted: secondary,
        muted_foreground: ring,
        accent: secondary,
        accent_foreground: grey(0.205),
        unread: Color::srgb(0x31_68_b7),
        mail_star: Color::srgb(0xb2_6a_00),
        destructive: oklch(0.577, 0.245, 27.325),
        destructive_foreground: sidebar,
        border: grey(0.922),
        input: oklch(0.82, 0.006, 260.0),
        ring,
        sidebar,
        sidebar_foreground: Color::srgb(0x3c_3c_40),
        sidebar_primary: grey(0.205),
        sidebar_primary_foreground: grey(0.985),
        sidebar_accent: oklch(0.936, 0.004, 260.0),
        sidebar_accent_foreground: grey(0.205),
        sidebar_border: grey(0.922),
        sidebar_ring: ring,
    }
}

fn dark() -> Theme {
    let sidebar = Color::srgb(0x10_10_11);
    let ring = Color::srgb(0xa0_a0_a5);

    Theme {
        dark: true,
        background: sidebar,
        foreground: Color::srgb(0xe7_e7_e9),
        card: grey(0.205),
        card_foreground: grey(0.985),
        popover: grey(0.205),
        popover_foreground: grey(0.985),
        primary: grey(0.922),
        primary_foreground: grey(0.205),
        secondary: oklch(0.226_45, 0.000_03, 271.152),
        secondary_foreground: grey(0.985),
        muted: grey(0.269),
        muted_foreground: ring,
        accent: grey(0.269),
        accent_foreground: grey(0.985),
        unread: Color::srgb(0x90_b8_ee),
        mail_star: Color::srgb(0xfa_c0_5c),
        destructive: oklch(0.704, 0.191, 22.216),
        destructive_foreground: sidebar,
        border: oklcha(1.0, 0.0, 0.0, 0.05),
        input: oklcha(1.0, 0.0, 0.0, 0.15),
        ring,
        sidebar,
        sidebar_foreground: Color::srgb(0xc1_c1_c4),
        sidebar_primary: oklch(0.488, 0.243, 264.376),
        sidebar_primary_foreground: grey(0.985),
        sidebar_accent: Color::srgb(0x24_24_26),
        sidebar_accent_foreground: grey(0.985),
        sidebar_border: oklcha(1.0, 0.0, 0.0, 0.08),
        sidebar_ring: ring,
    }
}
