//! Icons: the lucide ones the app uses, and the marks of mail and AI providers.
//!
//! Lucide draws a stroke 2 wide. Where the app writes `stroke-[1.65]` (most
//! of the shell) or `stroke-[1.8]`, say so with [`stroke`].

use crate::look::Look;
use rune::{Color, El, Icon, icon};

// Before the module below, which the macro reaches by textual scope.
macro_rules! lucide_icon {
    (@group $name:ident, $file:expr, $fill:literal, $body:literal) => {
        pub static $name: Icon = Icon {
            name: $file,
            view: 24.0,
            body: concat!(
                r#"<g fill=""#,
                $fill,
                r#"" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"#,
                $body,
                "</g>"
            ),
        };
    };
    ($name:ident, $file:literal, $body:literal) => {
        lucide_icon!(@group $name, $file, "none", $body);
    };
    (filled $name:ident, $file:literal, $body:literal) => {
        lucide_icon!(@group $name, $file, "currentColor", $body);
    };
}

// Generated, and compared after each run; rustfmt would rewrite it.
#[rustfmt::skip]
pub mod lucide;

/// `stroke-[1.65]`: toolbars, search and navigation in the shell.
pub const STROKE_SHELL: f32 = 1.65;
/// `stroke-[1.8]`: the sidebar's footer and small toggles.
pub const STROKE_SIDEBAR: f32 = 1.8;

/// A lucide icon with another stroke width, in units of its 24-unit box.
pub fn stroke(art: &'static Icon, size: f32, width: f32) -> El {
    icon(art, size).icon_stroke_scale(width / 2.0)
}

macro_rules! mark {
    ($name:ident, $file:literal) => {
        pub static $name: Icon = Icon::svg(
            concat!("kisa-", $file),
            include_str!(concat!("../assets/providers/", $file, ".svg")),
        );
    };
}

mark!(GMAIL, "gmail");
mark!(APPLE, "apple");
mark!(OUTLOOK, "outlook");
mark!(CODEX, "codex");
mark!(CLAUDE, "claude");
mark!(OPENCODE_LIGHT, "opencode-light");
mark!(OPENCODE_DARK, "opencode-dark");

/// Marks drawn in one colour: black on light surfaces, white on dark ones.
fn mono(look: Look) -> Color {
    look.theme.pick(Color::BLACK, Color::WHITE)
}

pub fn gmail(size: f32) -> El {
    icon(&GMAIL, size)
}

pub fn icloud(look: Look, size: f32) -> El {
    icon(&APPLE, size).color(mono(look))
}

pub fn outlook(size: f32) -> El {
    icon(&OUTLOOK, size)
}

pub fn codex(look: Look, size: f32) -> El {
    icon(&CODEX, size).color(mono(look))
}

pub fn claude(size: f32) -> El {
    icon(&CLAUDE, size)
}

pub fn opencode(look: Look, size: f32) -> El {
    icon(look.theme.pick(&OPENCODE_LIGHT, &OPENCODE_DARK), size)
}
