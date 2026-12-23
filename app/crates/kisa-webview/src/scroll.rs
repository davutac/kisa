//! Who gets a wheel gesture that starts over a message: the list around it, or something inside
//! the message that scrolls.
//!
//! The choice is made once, when the direction is clear, and holds until the next gesture, with
//! its momentum. Otherwise one side would see a beginning without an end. Events that arrive
//! before the choice wait and are handed over with it, so no movement is lost.

/// Which ways the content under the pointer can scroll inside the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Reach {
    pub left: bool,
    pub right: bool,
    pub up: bool,
    pub down: bool,
}

impl Reach {
    fn any(self) -> bool {
        self.left || self.right || self.up || self.down
    }

    /// Deltas are AppKit's: positive moves the content right and down, which shows more of what is
    /// to the left and above.
    pub fn takes(self, dx: f64, dy: f64) -> bool {
        if dx.abs() > dy.abs() {
            if dx > 0.0 { self.left } else { self.right }
        } else if dy > 0.0 {
            self.up
        } else {
            self.down
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    /// Fingers came to rest on the trackpad, or started to move.
    Start,
    Move,
    End,
    /// The system carries the gesture on after the fingers left.
    Momentum,
    /// A wheel with notches. Every event stands alone.
    Notch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Page,
    Rune,
}

/// How far a gesture must go before its direction is trusted, in points.
const CLEAR_DIRECTION: f64 = 3.0;

pub(crate) struct Gesture<E> {
    target: Option<Target>,
    waiting: Vec<E>,
    travelled: (f64, f64),
}

impl<E> Default for Gesture<E> {
    fn default() -> Self {
        Self {
            target: None,
            waiting: Vec::new(),
            travelled: (0.0, 0.0),
        }
    }
}

impl<E> Gesture<E> {
    /// Takes the next event and gives back the ones to deliver now, in order.
    pub fn route(
        &mut self,
        phase: Phase,
        (dx, dy): (f64, f64),
        reach: Reach,
        event: E,
    ) -> Option<(Target, Vec<E>)> {
        if phase == Phase::Notch {
            let target = if reach.takes(dx, dy) {
                Target::Page
            } else {
                Target::Rune
            };
            return Some((target, vec![event]));
        }

        let is_first = phase == Phase::Start && self.waiting.is_empty();

        if is_first {
            self.target = None;
            self.travelled = (0.0, 0.0);
        } else if self.target.is_none() && self.waiting.is_empty() {
            // The gesture started somewhere else and slid over this message.
            self.target = Some(Target::Rune);
        }

        if let Some(target) = self.target {
            return Some((target, vec![event]));
        }

        self.waiting.push(event);
        self.travelled.0 += dx;
        self.travelled.1 += dy;
        let (x, y) = self.travelled;
        let is_clear = x.abs().max(y.abs()) >= CLEAR_DIRECTION;

        // With nothing to scroll in the page there is nothing to decide.
        if !reach.any() || phase == Phase::End || is_clear {
            let target = if is_clear && reach.takes(x, y) {
                Target::Page
            } else {
                Target::Rune
            };
            self.target = Some(target);

            return Some((target, std::mem::take(&mut self.waiting)));
        }

        None
    }
}
