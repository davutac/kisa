//! Text styles, named after Tailwind's.
//!
//! Always give a line height: Rune's default is 1.25 times the size, which no
//! Kisa text uses. A Tailwind class with an arbitrary size and no `/line`
//! (`text-[13px]`) inherits its parent's *ratio*, so the same 13px text has
//! four different line heights in the app. Read it off the reference
//! screenshots' JSON, or use the ratio helpers:
//!
//! ```no_run
//! use kisa_kit::font;
//!
//! // `font-medium` in `text-xs/relaxed`
//! let label = font::medium(font::XS_RELAXED);
//! // `text-[13px]` inside a `text-sm` parent
//! let row = font::sized(13.0, font::leading::SM);
//! ```

use rune::TextStyle;

/// Line height as a multiple of the size.
pub mod leading {
    pub const NONE: f32 = 1.0;
    /// What a child of `text-xs` inherits.
    pub const XS: f32 = 16.0 / 12.0;
    pub const SNUG: f32 = 1.375;
    /// What a child of `text-sm` inherits.
    pub const SM: f32 = 20.0 / 14.0;
    /// `leading-normal`, and what the page itself hands down.
    pub const NORMAL: f32 = 1.5;
    pub const RELAXED: f32 = 1.625;
}

/// `text-[NNpx]/line` with the line in points.
pub const fn px(size: f32, line: f32) -> TextStyle {
    TextStyle::new(size, 400.0).lh(line)
}

/// A size under one of the [`leading`] ratios.
pub const fn sized(size: f32, ratio: f32) -> TextStyle {
    px(size, size * ratio)
}

pub const XS: TextStyle = px(12.0, 16.0);
/// `text-xs/relaxed`: buttons, fields, menus and most dialog text.
pub const XS_RELAXED: TextStyle = px(12.0, 19.5);
/// `text-[13px]/5`: list rows.
pub const LIST: TextStyle = px(13.0, 20.0);
pub const SM: TextStyle = px(14.0, 20.0);
pub const BASE: TextStyle = px(16.0, 24.0);
pub const LG: TextStyle = px(18.0, 28.0);
pub const XL: TextStyle = px(20.0, 28.0);

pub const fn weight(style: TextStyle, weight: f32) -> TextStyle {
    TextStyle { weight, ..style }
}

pub const fn medium(style: TextStyle) -> TextStyle {
    weight(style, 500.0)
}

pub const fn semibold(style: TextStyle) -> TextStyle {
    weight(style, 600.0)
}

/// Letter spacing in CSS `em`, which Rune takes in points.
pub const fn tracking(style: TextStyle, em: f32) -> TextStyle {
    style.tracking(style.size * em)
}

/// `tracking-tight`.
pub const fn tight(style: TextStyle) -> TextStyle {
    tracking(style, -0.025)
}

/// `tracking-wide`.
pub const fn wide(style: TextStyle) -> TextStyle {
    tracking(style, 0.025)
}

/// `tracking-wider`.
pub const fn wider(style: TextStyle) -> TextStyle {
    tracking(style, 0.05)
}

/// `tabular-nums`. Geist Mono needs nothing.
pub const fn tabular(style: TextStyle) -> TextStyle {
    style.features("'tnum' 1")
}
