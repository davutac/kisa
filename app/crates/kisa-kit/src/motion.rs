//! Animation curves and reduced motion settings.
//!
//! Nothing in Kisa springs, overshoots or staggers.
//!
//! Reversing a transition takes time proportional to the distance travelled.
//! An interrupted tween restarts from its current value for the full duration.
//! Use these helpers because Rune's default tween blends the old and new motion.

use rune::{Anim, AnimExt, Beat, Curve, Easing, El, LoopSpec, Sequence, Velocity};

/// Tailwind's default curve and its `ease-in-out` class. Not the CSS keyword
/// `ease-in-out`, which is [`Easing::EASE_IN_OUT`].
pub const TW: Easing = Easing::cubic(0.4, 0.0, 0.2, 1.0);
/// Tailwind's `ease-out` class. Rune's `Easing::EASE_OUT` is the CSS keyword,
/// which only the selection bar uses.
pub const TW_OUT: Easing = Easing::cubic(0.0, 0.0, 0.2, 1.0);
/// `animate-pulse`.
const PULSE: Easing = Easing::cubic(0.4, 0.0, 0.6, 1.0);

/// Shared animation durations in seconds.
pub mod secs {
    /// Tailwind's default: buttons, chevrons, disclosure panels, switches.
    pub const DEFAULT: f32 = 0.15;
    /// Popups, dialogs, tooltips and row backgrounds.
    pub const POPUP: f32 = 0.1;
    pub const TOAST: f32 = 0.4;
    pub const SIDEBAR: f32 = 0.2;
    /// A mail row travelling to its new place.
    pub const ROW_GLIDE: f32 = 0.24;
    /// A mail row, or an attachment pill, appearing or leaving.
    pub const ROW_FADE: f32 = 0.16;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    Full,
    /// System reduced motion stops tweens but keeps ordinary transitions and spinners.
    SystemReduced,
    /// Kisa's own Animations setting is off. Nothing moves, spinners included.
    Off,
}

/// The curves of the current [`Mode`]. Views never ask Rune about reduced
/// motion: `window_root` turns Rune's own policy off, because it would fade
/// what Kisa cuts and hold the spinners Kisa keeps turning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Motion {
    pub mode: Mode,
}

impl Motion {
    pub const fn new(animations: bool, system_reduced: bool) -> Self {
        let mode = match (animations, system_reduced) {
            (false, _) => Mode::Off,
            (true, true) => Mode::SystemReduced,
            (true, false) => Mode::Full,
        };
        Self { mode }
    }

    /// A Tailwind `transition-*` with its default curve, `duration` in seconds.
    pub fn css_transition(self, duration: f32) -> Anim {
        self.css_ease(duration, TW)
    }

    /// A CSS transition with a curve of its own.
    pub fn css_ease(self, duration: f32, easing: Easing) -> Anim {
        if self.mode == Mode::Off {
            return Anim::INSTANT;
        }
        Curve::tween_proportional(duration, easing)
    }

    /// A CSS transition marked `motion-safe:` or `motion-reduce:transition-none`.
    pub fn css_safe(self, duration: f32, easing: Easing) -> Anim {
        if self.mode != Mode::Full {
            return Anim::INSTANT;
        }
        Curve::tween_proportional(duration, easing)
    }

    /// A full-duration ease-in-out tween.
    pub fn motion_tween(self, duration: f32) -> Anim {
        self.motion_tween_with(duration, Easing::EASE_IN_OUT)
    }

    pub fn motion_tween_with(self, duration: f32, easing: Easing) -> Anim {
        if self.mode != Mode::Full {
            return Anim::INSTANT;
        }
        Curve::tween(duration, easing)
            .merge()
            .velocity(Velocity::Zero)
    }

    /// `animate-spin`. `None`: draw the element without a loop.
    pub fn spin(self) -> Option<LoopSpec> {
        (self.mode != Mode::Off).then(|| LoopSpec::rotation(1.0))
    }

    /// `animate-spin motion-reduce:animate-none`.
    pub fn spin_safe(self) -> Option<LoopSpec> {
        self.full().then(|| LoopSpec::rotation(1.0))
    }

    pub const fn full(self) -> bool {
        matches!(self.mode, Mode::Full)
    }

    pub const fn off(self) -> bool {
        matches!(self.mode, Mode::Off)
    }
}

/// `active:scale-[0.97]`. Not for a control that opens a popup, nor for the
/// buttons inside list rows.
pub fn press_scale(el: El, motion: Motion) -> El {
    let curve = motion.css_transition(secs::DEFAULT);
    el.press_scale(0.97).press_motion(curve, curve)
}

/// `animate-pulse`: opacity 1, .5, 1 over two seconds.
pub fn pulse(el: El, motion: Motion) -> El {
    static BEATS: [Beat; 3] = [
        Beat::new(0.0),
        Beat::new(1.0).opacity(0.5).easing(PULSE),
        Beat::new(2.0).opacity(1.0).easing(PULSE),
    ];
    if motion.off() {
        return el;
    }
    el.sequence(Sequence::new(&BEATS).repeating())
}
