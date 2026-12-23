//! The providers Kisa signs in to, floating around the sign-in block: they
//! drift and bounce off each other, the block and the window's edges. A tap
//! boops one away from the pointer; a press grabs one to drag it into the others
//! or flick it across the window. They are a pointer-only toy: hidden from
//! assistive technology and never focusable, since the text names the providers.
//! Narrow windows, where the tiles would crowd the text, leave them out; reduced
//! motion scatters them and holds them still.
//!
//! The simulation owns the tiles' places and writes them into `Live` values, so
//! a frame of drifting costs a redraw and no view commit. [`Tiles::poll`] steps
//! it; the host calls that from the window's poll.

use super::physics::{
    Body, Dice, Point, Rect, boop_body, hold_body, release_body, scatter_bodies, step_bodies,
};
use kisa_kit::icons::{self, lucide::AT_SIGN};
use kisa_kit::paint::{radius, shadow, shadows};
use kisa_kit::theme::pct;
use kisa_kit::{Look, Motion};
use rune::{Beat, Cursor, Drag, Easing, El, Live, Phase, Sequence, Shadow, Tx, el, icon, row};
use std::f32::consts::PI;
use std::time::Duration;

const PROVIDERS: [&str; 4] = ["gmail", "icloud", "outlook", "imap"];

/// Tailwind's `lg:`, below which there are no tiles.
const WIDE: f32 = 1024.0;

const TILE: f32 = 64.0;
const LOGO: f32 = 32.0;
/// Turns a body's centre into the tile's corner.
const TILE_HALF: f64 = 32.0;

/// Tiles stay out of the top strip, where the macOS traffic lights sit, and
/// keep a little clear of the window's other edges and the sign-in block.
const FIELD_TOP_INSET: f64 = 48.0;
const FIELD_INSET: f64 = 16.0;
const BLOCK_MARGIN: f64 = 12.0;

/// After a long frame (a hidden window, a busy main thread) the tiles step as
/// though only a short one passed, so they never tunnel through each other.
const MAX_STEP_SECONDS: f64 = 1.0 / 30.0;

const SQUISH_SECONDS: f64 = 0.45;
const FADE_IN: f32 = 0.4;
const LIFT: f32 = 0.15;

/// A press that travels less than this is a boop, not a drag.
const DRAG_THRESHOLD: f64 = 4.0;

/// A flick's speed is the pointer's over its last stretch of movement; a
/// pointer held still that long before letting go drops the tile instead.
const FLICK_WINDOW: f64 = 0.08;

/// Rotate 0, -14, 10, 0 degrees and scale 1, .8, 1.12, 1, each third eased.
static SQUISH: [Beat; 4] = [
    Beat::new(0.0),
    Beat::new(SQUISH_SECONDS / 3.0)
        .rotate(-14.0 * PI / 180.0)
        .scale(0.8)
        .easing(Easing::EASE_IN_OUT),
    Beat::new(SQUISH_SECONDS * 2.0 / 3.0)
        .rotate(10.0 * PI / 180.0)
        .scale(1.12)
        .easing(Easing::EASE_IN_OUT),
    Beat::new(SQUISH_SECONDS).easing(Easing::EASE_IN_OUT),
];

/// What one tile is drawn from.
struct Tile {
    corner: Live<[f32; 2]>,
    turn: Live<f32>,
    lift: Live<f32>,
    hovered: bool,
    /// How often it was booped. The logo is keyed by it, so that every boop
    /// plays the squish from its start.
    boops: u32,
}

impl Default for Tile {
    fn default() -> Self {
        Self {
            corner: Live::new([0.0, 0.0]),
            turn: Live::new(0.0),
            lift: Live::new(1.0),
            hovered: false,
            boops: 0,
        }
    }
}

struct Sample {
    at: Point,
    time: f64,
}

/// The pointer holding a tile, from press to release.
struct Grab {
    index: usize,
    /// From the pointer to the tile's centre, kept as the pointer moves.
    offset: Point,
    start: Point,
    dragged: bool,
    samples: Vec<Sample>,
}

/// The pointer's speed over its last stretch of movement, in points a second.
fn flick_velocity(samples: &[Sample], now: f64) -> Point {
    let mut recent = samples
        .iter()
        .filter(|sample| now - sample.time <= FLICK_WINDOW);
    let Some(first) = recent.next() else {
        return Point::default();
    };
    let last = recent.next_back().unwrap_or(first);
    let seconds = last.time - first.time;

    if seconds == 0.0 {
        return Point::default();
    }

    Point {
        x: (last.at.x - first.at.x) / seconds,
        y: (last.at.y - first.at.y) / seconds,
    }
}

/// The four tiles and the simulation behind them.
pub struct Tiles {
    tiles: [Tile; PROVIDERS.len()],
    /// Empty until the block has been laid out in a wide enough window.
    bodies: Vec<Body>,
    dice: Dice,
    grab: Option<Grab>,
    opacity: Live<f32>,
    /// The sign-in block and the window it is in, in window points.
    block: Option<[f32; 4]>,
    window: (f32, f32),
    /// The clock at the last step. `None` when time has not been running.
    stepped: Option<f64>,
}

impl Default for Tiles {
    fn default() -> Self {
        Self::with_dice(Dice::default())
    }
}

impl Tiles {
    pub fn with_dice(dice: Dice) -> Self {
        Self {
            tiles: Default::default(),
            bodies: Vec::new(),
            dice,
            grab: None,
            opacity: Live::new(0.0),
            block: None,
            window: (0.0, 0.0),
            stepped: None,
        }
    }

    /// Steps the simulation to `clock` and asks for the next frame. Under
    /// reduced motion it only places the tiles, and asks for nothing.
    pub fn poll(&mut self, clock: f64, motion: Motion, tx: &mut Tx) {
        let Some(block) = self.block.filter(|_| self.window.0 >= WIDE) else {
            self.stepped = None;
            return;
        };
        let [left, top, width, height] = block.map(f64::from);
        let field = Rect {
            left: FIELD_INSET - left,
            top: FIELD_TOP_INSET - top,
            right: f64::from(self.window.0) - FIELD_INSET - left,
            bottom: f64::from(self.window.1) - FIELD_INSET - top,
        };
        let block = Rect {
            left: -BLOCK_MARGIN,
            top: -BLOCK_MARGIN,
            right: width + BLOCK_MARGIN,
            bottom: height + BLOCK_MARGIN,
        };

        let since = clock - self.stepped.replace(clock).unwrap_or(clock);
        if self.bodies.is_empty() {
            self.bodies = scatter_bodies(PROVIDERS.len(), field, block, &mut self.dice);
            self.opacity.set(1.0);
        } else if !motion.full() {
            return;
        } else {
            let seconds = since.min(MAX_STEP_SECONDS);
            step_bodies(&mut self.bodies, field, block, seconds, &mut self.dice);
        }

        for (tile, body) in self.tiles.iter().zip(&self.bodies) {
            tile.corner
                .snap([(body.x - TILE_HALF) as f32, (body.y - TILE_HALF) as f32]);
            tile.turn.snap(body.angle.to_radians() as f32);
        }
        if motion.full() {
            tx.wake_after(Duration::ZERO);
        }
    }

    /// Notes where the sign-in block came to lie.
    pub(super) fn placed(&mut self, block: [f32; 4], tx: &mut Tx) {
        self.block = Some(block);
        tx.live_only();
        tx.wake_after(Duration::ZERO);
    }

    pub(super) fn resized(&mut self, window: (f32, f32), tx: &mut Tx) {
        self.window = window;
        tx.live_only();
        tx.wake_after(Duration::ZERO);
    }

    /// A held tile lifts more than a hovered one.
    fn lift(&self, index: usize) {
        let held = self.grab.as_ref().is_some_and(|grab| grab.index == index);
        let tile = &self.tiles[index];
        tile.lift.set(match (held, tile.hovered) {
            (true, _) => 1.1,
            (false, true) => 1.05,
            (false, false) => 1.0,
        });
    }

    fn hovered(&mut self, index: usize, inside: bool, tx: &mut Tx) {
        self.tiles[index].hovered = inside;
        self.lift(index);
        tx.live_only();
    }

    fn dragged(&mut self, index: usize, event: &Drag, tx: &mut Tx) {
        let (Some([left, top, ..]), Some(body)) = (self.block, self.bodies.get_mut(index)) else {
            return;
        };
        let [x, y] = event.window_point();
        let point = Point {
            x: f64::from(x - left),
            y: f64::from(y - top),
        };
        let now = event.time();

        match event.phase {
            Phase::Down => {
                if self.grab.is_some() {
                    return;
                }
                self.grab = Some(Grab {
                    index,
                    offset: Point {
                        x: body.x - point.x,
                        y: body.y - point.y,
                    },
                    start: point,
                    dragged: false,
                    samples: vec![Sample {
                        at: point,
                        time: now,
                    }],
                });
                let centre = Point {
                    x: body.x,
                    y: body.y,
                };
                hold_body(body, centre, Point::default());
                // Commits: the pointer's shape is the view's.
                self.lift(index);
            }
            Phase::Move => {
                tx.live_only();
                let Some(held) = self.grab.as_mut().filter(|grab| grab.index == index) else {
                    return;
                };
                let travelled = (point.x - held.start.x).hypot(point.y - held.start.y);
                held.dragged |= travelled > DRAG_THRESHOLD;
                held.samples
                    .retain(|sample| now - sample.time <= FLICK_WINDOW);
                held.samples.push(Sample {
                    at: point,
                    time: now,
                });
                let centre = Point {
                    x: point.x + held.offset.x,
                    y: point.y + held.offset.y,
                };
                hold_body(body, centre, flick_velocity(&held.samples, now));
            }
            Phase::Up => {
                let Some(held) = self.grab.take_if(|grab| grab.index == index) else {
                    return;
                };
                if held.dragged {
                    release_body(body, flick_velocity(&held.samples, now));
                } else {
                    release_body(body, Point::default());
                    if !event.cancelled() {
                        boop_body(body, point, &mut self.dice);
                        self.tiles[index].boops += 1;
                    }
                }
                self.lift(index);
            }
        }
    }
}

fn logo(look: Look, provider: &str) -> El {
    match provider {
        "gmail" => icons::gmail(LOGO),
        "icloud" => icons::icloud(look, LOGO),
        "outlook" => icons::outlook(LOGO),
        _ => icon(&AT_SIGN, LOGO).color(look.theme.muted_foreground),
    }
}

/// The tiles, to lay over the sign-in block from its top left corner.
pub(super) fn view<S: 'static>(
    state: &Tiles,
    lens: impl Fn(&mut S) -> &mut Tiles + Clone + 'static,
    look: Look,
) -> Vec<El> {
    if look.window.0 < WIDE {
        return Vec::new();
    }
    let theme = look.theme;
    let motion = look.motion;

    state
        .tiles
        .iter()
        .zip(PROVIDERS)
        .enumerate()
        .map(|(index, (tile, provider))| {
            let mut face = row().key(format!("logo-{}", tile.boops));
            if tile.boops > 0 && motion.full() {
                face = face.sequence(Sequence::new(&SQUISH));
            }
            let held = state.grab.as_ref().is_some_and(|grab| grab.index == index);
            let ring = Shadow {
                x: 0.0,
                y: 0.0,
                blur: 0.0,
                spread: 1.0,
                color: pct(theme.border, 0.6),
                inset: false,
            };
            let el = shadows(el(), shadow::MD)
                .key(provider)
                .absolute(0.0, 0.0)
                .size(TILE, TILE)
                .center()
                .radius(radius::XL3)
                .fill(theme.card)
                .box_shadow(ring)
                .cursor(if held { Cursor::Grabbing } else { Cursor::Grab })
                .a11y_hidden()
                .live_offset(&tile.corner)
                .live_rotation(&tile.turn)
                .live_scale(tile.lift.smooth_with(motion.motion_tween(LIFT)))
                .live_opacity(state.opacity.smooth_with(motion.motion_tween(FADE_IN)))
                .child(face.child(logo(look, provider)));
            // Held still, they only decorate; a press goes on moving the window
            // nowhere, as over any other element that is not to be dragged by.
            if !motion.full() {
                return el.no_window_drag();
            }
            let (hover, drag) = (lens.clone(), lens.clone());
            el.on_hover_change(move |s: &mut S, inside, tx: &mut Tx| {
                hover(s).hovered(index, inside, tx);
            })
            .on_drag(move |s: &mut S, event: &mut Drag, tx: &mut Tx| {
                drag(s).dragged(index, event, tx);
            })
        })
        .collect()
}
