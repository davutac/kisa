//! A list whose rows are moved by a handle: with the pointer, or by picking a
//! row up with Space, moving it with the arrows and putting it down again.
//!
//! The rows keep their places in the layout while one moves, and are drawn
//! shifted to where they would land. Only dropping changes the order, which
//! moves the layout by just what the shifts were, so nothing jumps.

use crate::island::island;
use crate::look::Look;
use crate::motion::secs;
use crate::ui::{Give, Lens};
use rune::{Anim, Drag, El, Key, KeyEvent, LiveRegion, Mods, Phase, Transition, Tx, col, el};
use std::rc::Rc;

/// A press becomes a drag after this many points.
const SLOP: f32 = 3.0;

/// The row on its way, if any.
#[derive(Default)]
pub struct SortableState {
    moving: Option<Moving>,
}

struct Moving {
    id: String,
    /// The order it would leave behind if it were dropped now.
    order: Vec<String>,
    /// How far the pointer has taken it. `None` while it moves by keyboard.
    pointer: Option<f32>,
}

impl SortableState {
    pub fn is_moving(&self) -> bool {
        self.moving.is_some()
    }
}

type Draw<S> = Box<dyn FnOnce(&Handle<S>) -> El>;

struct Row<S> {
    id: String,
    label: String,
    draw: Draw<S>,
}

pub struct SortableList<S> {
    key: String,
    name: String,
    gap: f32,
    rows: Vec<Row<S>>,
}

impl<S: 'static> SortableList<S> {
    pub fn new(key: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            name: name.into(),
            gap: 0.0,
            rows: Vec::new(),
        }
    }

    pub fn gap(mut self, points: f32) -> Self {
        self.gap = points;
        self
    }

    /// `label` is what the row is called when its moves are read out. `draw`
    /// gets the [`Handle`], to put on the row's button for moving it.
    pub fn row(
        mut self,
        id: impl Into<String>,
        label: impl Into<String>,
        draw: impl FnOnce(&Handle<S>) -> El + 'static,
    ) -> Self {
        self.rows.push(Row {
            id: id.into(),
            label: label.into(),
            draw: Box::new(draw),
        });
        self
    }

    /// `on_order` gets the ids in their new order, once a row was dropped in
    /// a new place.
    pub fn build(
        self,
        look: Look,
        state: &SortableState,
        lens: impl Fn(&mut S) -> &mut SortableState + 'static,
        on_order: impl Fn(&mut S, Vec<String>, &mut Tx) + 'static,
    ) -> El {
        let lens: Lens<S, SortableState> = Rc::new(lens);
        let commit: Give<S, Vec<String>> = Rc::new(on_order);
        let ids: Rc<[String]> = self.rows.iter().map(|row| row.id.clone()).collect();
        // A move does not outlive a row that left the list or joined it.
        let moving = state.moving.as_ref().filter(|moving| {
            moving.order.len() == ids.len() && ids.iter().all(|id| moving.order.contains(id))
        });
        let rects: Rc<[Span]> = ids
            .iter()
            .map(|id| {
                rune::memo::window_layout_with(&row_key(&self.key, id), |rect| Span {
                    top: rect[1],
                    height: rect[3],
                })
                .unwrap_or_default()
            })
            .collect();
        let shifts = shifts(&ids, &rects, moving, self.gap);
        let slide = look.motion.motion_tween(secs::SIDEBAR);

        let mut list = col()
            .key(self.key.clone())
            .role("list")
            .label(self.name)
            .items_stretch()
            .gap(self.gap);
        for (row, shift) in self.rows.into_iter().zip(shifts) {
            let here = moving.filter(|moving| moving.id == row.id);
            let dragged = here.is_some_and(|moving| moving.pointer.is_some());
            let handle = Handle {
                id: row.id.clone(),
                label: row.label.clone(),
                moving: here.is_some(),
                ids: Rc::clone(&ids),
                rects: Rc::clone(&rects),
                lens: Rc::clone(&lens),
                commit: Rc::clone(&commit),
            };
            let mut shell = el()
                .key(row_key(&self.key, &row.id))
                .role("listitem")
                .label(row.label)
                .transition(Transition::none())
                .offset(0.0, shift)
                // Without a move going on, the layout itself has moved, and
                // the shift goes in the same frame.
                .offset_motion(if moving.is_none() || dragged {
                    Anim::INSTANT
                } else {
                    slide
                });
            if dragged {
                shell = shell.raise();
            }
            list = list.child(island(shell, (row.draw)(&handle)));
        }
        list
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Span {
    top: f32,
    height: f32,
}

impl Span {
    fn middle(self) -> f32 {
        self.top + self.height / 2.0
    }
}

/// How far each row is drawn from where the layout has it.
fn shifts(ids: &[String], rects: &[Span], moving: Option<&Moving>, gap: f32) -> Vec<f32> {
    let Some(moving) = moving else {
        return vec![0.0; ids.len()];
    };
    let place = |id: &String| ids.iter().position(|other| other == id);
    let mut shifts = vec![0.0; ids.len()];
    let mut top = rects.first().map_or(0.0, |span| span.top);
    for id in &moving.order {
        let Some(at) = place(id) else { continue };
        shifts[at] = match moving.pointer {
            Some(by) if *id == moving.id => by,
            _ => top - rects[at].top,
        };
        top += rects[at].height + gap;
    }
    shifts
}

/// The order while row `at` is `by` points from its place.
fn order_at(ids: &[String], rects: &[Span], at: usize, by: f32) -> Vec<String> {
    let (top, bottom) = (rects[at].top + by, rects[at].top + rects[at].height + by);
    let to = (0..ids.len())
        .filter(|other| match other.cmp(&at) {
            std::cmp::Ordering::Less => rects[*other].middle() <= top,
            std::cmp::Ordering::Equal => false,
            std::cmp::Ordering::Greater => rects[*other].middle() < bottom,
        })
        .count();
    moved_to(ids, &ids[at], to)
}

fn moved_to(order: &[String], id: &str, to: usize) -> Vec<String> {
    let mut order: Vec<String> = order.iter().filter(|other| *other != id).cloned().collect();
    order.insert(to.min(order.len()), id.to_owned());
    order
}

fn row_key(list: &str, id: &str) -> String {
    format!("{list}-{id}")
}

/// What makes a button move its row.
pub struct Handle<S> {
    id: String,
    label: String,
    moving: bool,
    ids: Rc<[String]>,
    rects: Rc<[Span]>,
    lens: Lens<S, SortableState>,
    commit: Give<S, Vec<String>>,
}

impl<S: 'static> Handle<S> {
    /// Whether this row is on its way, for the look of its button.
    pub fn is_moving(&self) -> bool {
        self.moving
    }

    /// Wires a button that has no `on_press` of its own.
    pub fn wire(&self, button: El) -> El {
        let (ids, lens, commit) = (
            Rc::clone(&self.ids),
            Rc::clone(&self.lens),
            Rc::clone(&self.commit),
        );
        let (id, label) = (self.id.clone(), self.label.clone());
        let by_key = move |s: &mut S, event: &KeyEvent, tx: &mut Tx| {
            if event.mods != Mods::default() {
                return false;
            }
            let toggles = match &event.key {
                Key::Enter => true,
                Key::Text(text) => text == " ",
                _ => false,
            };
            let state = lens(s);
            let Some(moving) = state.moving.as_mut().filter(|moving| moving.id == id) else {
                if toggles {
                    let at = ids.iter().position(|other| *other == id).unwrap_or(0);
                    say(tx, &format!("Picked up {label}, {}.", place(at, ids.len())));
                    state.moving = Some(Moving {
                        id: id.clone(),
                        order: ids.to_vec(),
                        pointer: None,
                    });
                }
                return toggles;
            };
            let count = moving.order.len();
            let at = moving
                .order
                .iter()
                .position(|other| *other == id)
                .unwrap_or(0);
            let to = match &event.key {
                Key::Up => at.saturating_sub(1),
                Key::Down => (at + 1).min(count - 1),
                Key::Home => 0,
                Key::End => count - 1,
                Key::Escape => {
                    state.moving = None;
                    let at = ids.iter().position(|other| *other == id).unwrap_or(0);
                    say(tx, &format!("Moved {label} back to {}.", place(at, count)));
                    return true;
                }
                _ if toggles => {
                    say(tx, &format!("Dropped {label} at {}.", place(at, count)));
                    let order = std::mem::take(&mut moving.order);
                    state.moving = None;
                    if order[..] != ids[..] {
                        commit(s, order, tx);
                    }
                    return true;
                }
                _ => return false,
            };
            if to != at {
                moving.order = moved_to(&moving.order, &id, to);
                say(tx, &format!("{label}, {}.", place(to, count)));
            }
            true
        };

        let (ids, rects, lens, commit) = (
            Rc::clone(&self.ids),
            Rc::clone(&self.rects),
            Rc::clone(&self.lens),
            Rc::clone(&self.commit),
        );
        let id = self.id.clone();
        let by_pointer = move |s: &mut S, event: &mut Drag, tx: &mut Tx| {
            let Some(at) = ids.iter().position(|other| *other == id) else {
                return;
            };
            let state = lens(s);
            match event.phase {
                Phase::Down => {}
                Phase::Move => {
                    let dragging = state
                        .moving
                        .as_ref()
                        .is_some_and(|moving| moving.pointer.is_some());
                    if !dragging && event.dy.abs() < SLOP {
                        return tx.live_only();
                    }
                    state.moving = Some(Moving {
                        id: id.clone(),
                        order: order_at(&ids, &rects, at, event.dy),
                        pointer: Some(event.dy),
                    });
                }
                Phase::Up => {
                    let Some(moving) = state.moving.take_if(|moving| moving.pointer.is_some())
                    else {
                        return;
                    };
                    if !event.escaped && moving.order[..] != ids[..] {
                        commit(s, moving.order, tx);
                    }
                }
            }
        };
        button
            .checked(self.moving)
            .on_key(by_key)
            .on_drag(by_pointer)
    }
}

fn place(at: usize, count: usize) -> String {
    format!("position {} of {count}", at + 1)
}

fn say(tx: &mut Tx, message: &str) {
    tx.announce(message, LiveRegion::Assertive);
}
