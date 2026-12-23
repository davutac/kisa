//! The edge between two panes that can be dragged: the sidebar's.

use crate::look::Look;
use crate::motion::secs;
use rune::{Anim, AnimExt, Cursor, Drag, El, Key, KeyEvent, Mods, Phase, Transition, Tx, el};
use std::rc::Rc;

/// How wide the part is that takes the pointer.
const TARGET: f32 = 7.0;
/// The pointer has to rest on the edge before the line shows.
const REST: f32 = 0.15;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SplitterState {
    /// The value the drag began with.
    from: Option<f32>,
    hovered: bool,
    focused: bool,
}

impl SplitterState {
    pub fn is_dragging(&self) -> bool {
        self.from.is_some()
    }
}

type Set<S> = Rc<dyn Fn(&mut S, f32, &mut Tx)>;

pub struct Splitter<S> {
    key: String,
    name: String,
    value: f32,
    min: f32,
    max: f32,
    step: f32,
    reset: f32,
    change: Option<Set<S>>,
    commit: Option<Set<S>>,
}

impl<S: 'static> Splitter<S> {
    /// `value` is the width of the pane before the edge. Double-clicking goes
    /// back to `reset`.
    pub fn new(key: impl Into<String>, name: impl Into<String>, value: f32, reset: f32) -> Self {
        Self {
            key: key.into(),
            name: name.into(),
            value,
            min: 0.0,
            max: f32::INFINITY,
            step: 16.0,
            reset,
            change: None,
            commit: None,
        }
    }

    pub fn range(mut self, min: f32, max: f32) -> Self {
        self.min = min;
        self.max = max;
        self
    }

    pub fn step(mut self, step: f32) -> Self {
        self.step = step;
        self
    }

    /// Runs for every new width, also while dragging.
    pub fn on_change(mut self, run: impl Fn(&mut S, f32, &mut Tx) + 'static) -> Self {
        self.change = Some(Rc::new(run));
        self
    }

    /// Runs once a key or a drag has settled on a width: the time to save it.
    pub fn on_commit(mut self, run: impl Fn(&mut S, f32, &mut Tx) + 'static) -> Self {
        self.commit = Some(Rc::new(run));
        self
    }

    /// Put it last in the pane before the edge, or in anything else that ends
    /// there and does not clip: it lies half over either side.
    pub fn build(
        self,
        look: Look,
        state: &SplitterState,
        lens: impl Fn(&mut S) -> &mut SplitterState + 'static,
    ) -> El {
        let lens = Rc::new(lens);
        let (min, max) = (self.min, self.max);
        let clamp = move |value: f32| value.max(min).min(max.max(min)).round();
        let (value, step, reset) = (self.value, self.step, self.reset);
        let (change, commit) = (self.change, self.commit);
        let settle = {
            let (change, commit) = (change.clone(), commit.clone());
            move |s: &mut S, to: f32, tx: &mut Tx| {
                let to = clamp(to);
                if to == value {
                    return;
                }
                if let Some(change) = &change {
                    change(s, to, tx);
                }
                if let Some(commit) = &commit {
                    commit(s, to, tx);
                }
            }
        };
        let on_key = settle.clone();
        let (dragged, hovered, focused) = (Rc::clone(&lens), Rc::clone(&lens), lens);

        let lit = state.is_dragging() || state.focused || state.hovered;
        let mut curve = look.motion.css_transition(secs::DEFAULT);
        if state.hovered && !state.is_dragging() && !state.focused {
            curve = if look.motion.off() {
                Anim::INSTANT.delay(REST)
            } else {
                curve.delay(REST)
            };
        }
        let line = el()
            .pin(Some(2.0), Some(0.0), None, Some(0.0))
            .w(2.0)
            .fill(look.theme.sidebar_ring)
            .animated_changes()
            .transition(Transition::none())
            .opacity(if lit { 1.0 } else { 0.0 })
            .opacity_motion(curve)
            .inert()
            .a11y_hidden();

        el().key(self.key)
            .pin(None, Some(0.0), Some(-4.0), Some(0.0))
            .w(TARGET)
            .cursor(Cursor::ResizeColumn)
            .role("separator")
            .label(self.name)
            .range_value(f64::from(value), f64::from(min), f64::from(max))
            .focusable(true)
            .no_focus_ring()
            .on_hover_change(move |s: &mut S, inside, _| hovered(s).hovered = inside)
            .on_focus_change(move |s: &mut S, inside, tx: &mut Tx| {
                focused(s).focused = inside && tx.focus_visible();
            })
            .on_key(move |s: &mut S, event: &KeyEvent, tx: &mut Tx| {
                if event.mods != Mods::default() {
                    return false;
                }
                let to = match event.key {
                    Key::Left => value - step,
                    Key::Right => value + step,
                    Key::Home => min,
                    Key::End => max,
                    _ => return false,
                };
                on_key(s, to, tx);
                true
            })
            .on_drag(
                move |s: &mut S, event: &mut Drag, tx: &mut Tx| match event.phase {
                    Phase::Down => {
                        if event.clicks == 2 {
                            settle(s, reset, tx);
                        } else {
                            dragged(s).from = Some(value);
                        }
                    }
                    Phase::Move => {
                        let Some(from) = dragged(s).from else { return };
                        let to = clamp(from + event.dx);
                        if to == value {
                            tx.live_only();
                        } else if let Some(change) = &change {
                            change(s, to, tx);
                        }
                    }
                    Phase::Up => {
                        let Some(from) = dragged(s).from.take() else {
                            return;
                        };
                        if event.escaped {
                            if let Some(change) = &change {
                                change(s, from, tx);
                            }
                        } else if value != from
                            && let Some(commit) = &commit
                        {
                            commit(s, value, tx);
                        }
                    }
                },
            )
            .child(line)
    }
}
