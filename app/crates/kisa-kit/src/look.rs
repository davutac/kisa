//! What every component is drawn with.

use crate::motion::{Mode, Motion};
use crate::theme::{self, Theme};
use rune::{Color, ColorScheme, Cx};

/// The colours and the motion of this commit. Cheap to copy; pass it by value.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub theme: &'static Theme,
    pub motion: Motion,
    /// The window is at least 768 wide, Tailwind's `md:`. Fields set their
    /// text at 12 then and at 14 below it.
    pub md: bool,
    /// The window's size in points, for popups that must know their room.
    pub window: (f32, f32),
    /// Behind selected text, in fields and elsewhere.
    pub selection: Color,
}

impl Look {
    /// Resolves the user's settings against the system's.
    pub fn read<S>(cx: &Cx<S>, scheme: ColorScheme, animations: bool) -> Self {
        let dark = match scheme {
            ColorScheme::System => cx.system_dark(),
            ColorScheme::Light => false,
            ColorScheme::Dark => true,
        };
        Self {
            theme: Theme::of(dark),
            motion: Motion::new(animations, cx.system_reduced_motion()),
            md: cx.window_size().0 >= 768.0,
            window: cx.window_size(),
            selection: theme::selection(
                theme::selection_for(cx.selection_color(), cx.system_dark(), dark),
                dark,
            ),
        }
    }

    /// What a part kept with `rune::memo` puts in its version. The window's size is not in it, so
    /// that a resize keeps such parts: one that reads `window` has to add it.
    pub fn stamp(&self) -> Stamp {
        Stamp {
            is_dark: self.theme.dark,
            motion: self.motion.mode,
            md: self.md,
            selection: self.selection,
        }
    }
}

/// See [`Look::stamp`].
#[derive(Clone, Copy, Debug, PartialEq, Hash)]
pub struct Stamp {
    is_dark: bool,
    motion: Mode,
    md: bool,
    selection: Color,
}
