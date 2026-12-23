//! Which page a message is shown on.
//!
//! Most HTML mail is written for a white page: the sender picks dark greys for
//! text and leaves the background to the client. Painting that on a dark card
//! turns a signature into dark on dark. So a message that brings colours of
//! its own gets a light page, or is repaired for the dark card, and one that
//! brings none follows the app's theme.

use std::sync::LazyLock;

use regex::Regex;

use crate::js_text::js_space;
use crate::pattern;

static AUTHOR_COLOR: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"(?i)<font\b|[",
        js_space!(),
        "]bgcolor[",
        js_space!(),
        r#"]*=|[;{"'"#,
        js_space!(),
        "]color[",
        js_space!(),
        r#"]*:|[;{"'"#,
        js_space!(),
        "]background(?:-color)?[",
        js_space!(),
        "]*:"
    ))
});

static DARK_SCHEME: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        "(?i)prefers-color-scheme[",
        js_space!(),
        "]*:[",
        js_space!(),
        "]*dark"
    ))
});

/// Whether a message picks colours of its own, for text or backgrounds.
#[must_use]
pub fn has_own_colors(html: &str) -> bool {
    AUTHOR_COLOR.is_match(html)
}

/// Whether a message carries a rule for dark mode. That is no promise it reads
/// well on a dark page: the rule often only swaps a logo.
#[must_use]
pub fn has_dark_scheme_rule(html: &str) -> bool {
    DARK_SCHEME.is_match(html)
}

/// The app's resolved theme, which the message follows in place of the
/// system's setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorScheme {
    Light,
    Dark,
}

impl ColorScheme {
    pub(crate) fn css(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
}

/// The page a message ends up on: its own light one, or the app's card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    Dark,
    Light,
}

impl Surface {
    /// What the `ADAPT_COLORS` script returned.
    #[must_use]
    pub fn from_script(value: &str) -> Option<Self> {
        match value {
            "dark" => Some(Self::Dark),
            "light" => Some(Self::Light),
            _ => None,
        }
    }
}

/// What a message's markup says about its colours. Worked out once per
/// message and kept: both answers read the whole message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MessageColors {
    pub has_own_colors: bool,
    pub has_dark_rule: bool,
}

impl MessageColors {
    #[must_use]
    pub fn of(html: &str) -> Self {
        Self {
            has_own_colors: has_own_colors(html),
            has_dark_rule: has_dark_scheme_rule(html),
        }
    }

    /// The page a message starts on, given the theme and whether the reader
    /// asked to see it as its sender coloured it.
    #[must_use]
    pub fn plan(self, scheme: ColorScheme, shows_own_colors: bool) -> SurfacePlan {
        let is_dark = scheme == ColorScheme::Dark;
        let adapts = self.has_own_colors && is_dark && !shows_own_colors;

        SurfacePlan {
            // A message with a dark-mode rule of its own is not given a light
            // page unless the reader asks: it may already be dressed for a
            // dark one.
            repair_fallback: adapts.then_some(if self.has_dark_rule {
                Surface::Dark
            } else {
                Surface::Light
            }),
            starts_light: !adapts
                && self.has_own_colors
                && (shows_own_colors || !self.has_dark_rule),
            may_choose: self.has_own_colors && is_dark,
            shows_own_colors,
        }
    }
}

/// How a message is dressed while the theme and the reader's choice hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SurfacePlan {
    /// Set when the message is repaired for the dark card once it is parsed:
    /// the page it falls back to if it turns out to be built from backgrounds.
    pub repair_fallback: Option<Surface>,
    /// Whether the document is given a light page from the start.
    pub starts_light: bool,
    may_choose: bool,
    shows_own_colors: bool,
}

impl SurfacePlan {
    /// Whether the message sits on a light page, once the repair has said where
    /// it ended (`Surface::from_script`). Nothing said means dark, as the
    /// document starts there.
    #[must_use]
    pub fn is_light(self, settled: Option<Surface>) -> bool {
        self.starts_light || (self.repair_fallback.is_some() && settled == Some(Surface::Light))
    }

    /// Whether to offer the switch between the sender's colours and adapted
    /// ones: not for a message that stays on its light page either way.
    #[must_use]
    pub fn can_choose_colors(self, settled: Option<Surface>) -> bool {
        self.may_choose && (self.shows_own_colors || !self.is_light(settled))
    }
}
