//! Geist and Geist Mono for Rune's `AppSpec`.
//!
//! The WOFF2 subsets come unchanged from `@fontsource-variable/geist` and
//! `@fontsource-variable/geist-mono`. Ship their SIL Open Font Licenses in
//! `assets/fonts/LICENSE-*.txt` with the app. Italics use a slanted upright face.

use rune::{AppSpec, FontSmoothing};

macro_rules! font {
    ($name:literal) => {
        include_bytes!(concat!("../assets/fonts/", $name, "-wght-normal.woff2"))
    };
}

/// Every subset. Rune picks a face per character, as `unicode-range` does.
pub static FILES: &[&[u8]] = &[
    font!("geist-latin"),
    font!("geist-latin-ext"),
    font!("geist-cyrillic"),
    font!("geist-cyrillic-ext"),
    font!("geist-vietnamese"),
    font!("geist-mono-latin"),
    font!("geist-mono-latin-ext"),
    font!("geist-mono-cyrillic"),
    font!("geist-mono-cyrillic-ext"),
    font!("geist-mono-vietnamese"),
    font!("geist-mono-symbols2"),
];

/// Sans and mono. The files call themselves "Geist", not "Geist Variable".
pub const FAMILIES: (&str, &str) = ("Geist", "Geist Mono, ui-monospace");

/// The main window's `antialiased`. The account setup and attachment preview
/// windows do not have the class, so they take [`FontSmoothing::On`].
pub const MAIN_SMOOTHING: FontSmoothing = FontSmoothing::Off;

/// `spec` with Kisa's fonts.
pub fn with_fonts<S: 'static>(spec: AppSpec<S>) -> AppSpec<S> {
    AppSpec {
        fonts: FILES,
        families: FAMILIES,
        ..spec
    }
}
