//! The little physics behind the login screen's floating provider tiles, ported
//! line for line from `components/accounts/provider-tile-physics.ts`.
//!
//! Tiles are equal discs that drift at a calm cruising speed, bounce off one
//! another, off the sign-in block they float around and off the window's edges,
//! and take a kick when booped. A tile the pointer holds follows the pointer and
//! shoves the others like an immovable wall; let go, it flies off at the
//! pointer's speed. Numbers are `f64`, as JavaScript's are.

use std::f64::consts::TAU;
use std::hash::{BuildHasher, RandomState};

pub struct Body {
    /// Centre, in the sign-in block's coordinates.
    pub x: f64,
    pub y: f64,
    /// Velocity, in points a second.
    pub vx: f64,
    pub vy: f64,
    /// Tilt in degrees, and how fast it is turning in degrees a second.
    pub angle: f64,
    pub spin: f64,
    /// Held by the pointer: placed by it rather than by the simulation.
    pub held: bool,
}

#[derive(Clone, Copy)]
pub struct Rect {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

#[derive(Clone, Copy, Default)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// Half a 64-point tile, plus a hair so tilted corners don't overlap.
pub const TILE_RADIUS: f64 = 34.0;

const CRUISE_SPEED: f64 = 18.0;

/// How quickly a tile's speed settles back to cruising after a kick or a
/// slowdown, per second.
const SPEED_SETTLE_RATE: f64 = 1.2;

/// How much a tile's heading wanders, in radians a second.
const HEADING_WANDER: f64 = 0.8;
const RESTITUTION: f64 = 0.9;
const BOOP_SPEED: f64 = 320.0;
const BOOP_SPIN: f64 = 240.0;

/// A flick faster than this would cross the field before the eye follows it.
const MAX_FLICK_SPEED: f64 = 1400.0;

/// A held tile that stops moving stops shoving others almost at once.
const HELD_SPEED_SETTLE_RATE: f64 = 12.0;

/// How much of a glancing hit turns into spin.
const SPIN_FROM_GLANCE: f64 = 0.6;
const SPIN_SETTLE_RATE: f64 = 1.5;
const TILT_SETTLE_RATE: f64 = 0.4;

/// Stands in for `Math.random()`. Nothing but the tiles' paths depends on it.
pub struct Dice(u64);

impl Default for Dice {
    fn default() -> Self {
        Self::seeded(RandomState::new().hash_one(0_u8))
    }
}

impl Dice {
    /// The same seed gives the same paths, for pictures that can be compared.
    pub fn seeded(seed: u64) -> Self {
        Self(seed)
    }

    /// `SplitMix64`, scaled to 0 up to but not including 1.
    fn roll(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 11) as f64 / (1_u64 << 53) as f64
    }

    fn random(&mut self, min: f64, max: f64) -> f64 {
        min + self.roll() * (max - min)
    }
}

/// Unlike `f64::clamp`, takes bounds the wrong way round, as a window too small
/// for its field gives.
fn clamp(value: f64, min: f64, max: f64) -> f64 {
    max.min(min.max(value))
}

fn settle(rate: f64, seconds: f64) -> f64 {
    1.0 - (-rate * seconds).exp()
}

fn is_clear(x: f64, y: f64, block: Rect, bodies: &[Body]) -> bool {
    let inside_block = x + TILE_RADIUS > block.left
        && x - TILE_RADIUS < block.right
        && y + TILE_RADIUS > block.top
        && y - TILE_RADIUS < block.bottom;

    !inside_block
        && bodies
            .iter()
            .all(|other| (other.x - x).hypot(other.y - y) > TILE_RADIUS * 2.0)
}

/// Scatters `count` tiles across the field, clear of the block and of each
/// other, each heading off in its own direction. A field too crowded to fit them
/// cleanly still places every tile; the first steps push them apart.
pub fn scatter_bodies(count: usize, field: Rect, block: Rect, dice: &mut Dice) -> Vec<Body> {
    let mut bodies: Vec<Body> = Vec::with_capacity(count);

    for _ in 0..count {
        let mut x = 0.0;
        let mut y = 0.0;

        for _ in 0..100 {
            x = dice.random(field.left + TILE_RADIUS, field.right - TILE_RADIUS);
            y = dice.random(field.top + TILE_RADIUS, field.bottom - TILE_RADIUS);

            if is_clear(x, y, block, &bodies) {
                break;
            }
        }

        let heading = dice.random(0.0, TAU);
        bodies.push(Body {
            x,
            y,
            vx: heading.cos() * CRUISE_SPEED,
            vy: heading.sin() * CRUISE_SPEED,
            angle: dice.random(-10.0, 10.0),
            spin: 0.0,
            held: false,
        });
    }

    bodies
}

/// Kicks a tile straight away from `point`, or anywhere when hit dead on.
pub fn boop_body(body: &mut Body, point: Point, dice: &mut Dice) {
    let dx = body.x - point.x;
    let dy = body.y - point.y;

    let angle = if dx == 0.0 && dy == 0.0 {
        dice.random(0.0, TAU)
    } else {
        dy.atan2(dx)
    };

    body.vx += angle.cos() * BOOP_SPEED;
    body.vy += angle.sin() * BOOP_SPEED;
    body.spin += if dice.roll() < 0.5 {
        -BOOP_SPIN
    } else {
        BOOP_SPIN
    };
}

/// Moves a held tile to where the pointer put it, at the pointer's speed.
pub fn hold_body(body: &mut Body, centre: Point, velocity: Point) {
    body.held = true;
    body.x = centre.x;
    body.y = centre.y;
    body.vx = velocity.x;
    body.vy = velocity.y;
}

/// Lets a held tile go, flying on at `velocity` up to a sane top speed.
pub fn release_body(body: &mut Body, velocity: Point) {
    body.held = false;
    let speed = velocity.x.hypot(velocity.y);
    let scale = if speed > MAX_FLICK_SPEED {
        MAX_FLICK_SPEED / speed
    } else {
        1.0
    };
    body.vx = velocity.x * scale;
    body.vy = velocity.y * scale;
}

fn drift(body: &mut Body, seconds: f64, dice: &mut Dice) {
    body.spin -= body.spin * settle(SPIN_SETTLE_RATE, seconds);
    body.angle += body.spin * seconds;
    body.angle -= body.angle * settle(TILT_SETTLE_RATE, seconds);

    if body.held {
        let fade = 1.0 - settle(HELD_SPEED_SETTLE_RATE, seconds);
        body.vx *= fade;
        body.vy *= fade;

        return;
    }

    let speed = body.vx.hypot(body.vy);

    let heading = if speed == 0.0 {
        dice.random(0.0, TAU)
    } else {
        body.vy.atan2(body.vx)
    } + dice.random(-HEADING_WANDER, HEADING_WANDER) * seconds;

    let settled = speed + (CRUISE_SPEED - speed) * settle(SPEED_SETTLE_RATE, seconds);

    body.vx = heading.cos() * settled;
    body.vy = heading.sin() * settled;
    body.x += body.vx * seconds;
    body.y += body.vy * seconds;
}

/// Pushes a tile out along the normal and reflects its velocity off it.
fn bounce(body: &mut Body, nx: f64, ny: f64) {
    let along = body.vx * nx + body.vy * ny;

    if along >= 0.0 || body.held {
        return;
    }

    body.vx -= (1.0 + RESTITUTION) * along * nx;
    body.vy -= (1.0 + RESTITUTION) * along * ny;
    // The part of the motion that slid along the surface sets it turning.
    body.spin += (body.vx * -ny + body.vy * nx) * SPIN_FROM_GLANCE;
}

fn collide_bodies(a: &mut Body, b: &mut Body) {
    // A held tile is an immovable wall: the free one takes the whole hit.
    let share_a = if a.held { 0.0 } else { 1.0 };
    let share_b = if b.held { 0.0 } else { 1.0 };
    let shares = share_a + share_b;
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let distance = dx.hypot(dy);

    if shares == 0.0 || distance >= TILE_RADIUS * 2.0 || distance == 0.0 {
        return;
    }

    let nx = dx / distance;
    let ny = dy / distance;
    let overlap = TILE_RADIUS * 2.0 - distance;
    a.x -= (nx * overlap * share_a) / shares;
    a.y -= (ny * overlap * share_a) / shares;
    b.x += (nx * overlap * share_b) / shares;
    b.y += (ny * overlap * share_b) / shares;

    let closing = (b.vx - a.vx) * nx + (b.vy - a.vy) * ny;

    if closing >= 0.0 {
        return;
    }

    let impulse = (-(1.0 + RESTITUTION) * closing) / shares;
    a.vx -= impulse * nx * share_a;
    a.vy -= impulse * ny * share_a;
    b.vx += impulse * nx * share_b;
    b.vy += impulse * ny * share_b;

    let glance = (b.vx - a.vx) * -ny + (b.vy - a.vy) * nx;
    a.spin += glance * SPIN_FROM_GLANCE * share_a;
    b.spin -= glance * SPIN_FROM_GLANCE * share_b;
}

/// The way out of `block` closest to a point inside it: how far its side is, and
/// the outward normal there.
fn nearest_exit(body: &Body, block: Rect) -> (f64, f64, f64) {
    let exits = [
        (block.right - body.x, 1.0, 0.0),
        (body.y - block.top, 0.0, -1.0),
        (block.bottom - body.y, 0.0, 1.0),
    ];
    let mut closest = (body.x - block.left, -1.0, 0.0);

    for exit in exits {
        if exit.0 < closest.0 {
            closest = exit;
        }
    }

    closest
}

/// Keeps a tile out of the sign-in block, bouncing it off the nearest side.
fn collide_block(body: &mut Body, block: Rect) {
    let nearest_x = clamp(body.x, block.left, block.right);
    let nearest_y = clamp(body.y, block.top, block.bottom);
    let dx = body.x - nearest_x;
    let dy = body.y - nearest_y;
    let distance = dx.hypot(dy);

    if distance >= TILE_RADIUS {
        return;
    }

    if distance > 0.0 {
        let nx = dx / distance;
        let ny = dy / distance;
        body.x = nearest_x + nx * TILE_RADIUS;
        body.y = nearest_y + ny * TILE_RADIUS;
        bounce(body, nx, ny);

        return;
    }

    // The centre got inside: leave by the closest side.
    let (gap, nx, ny) = nearest_exit(body, block);
    body.x += nx * (gap + TILE_RADIUS);
    body.y += ny * (gap + TILE_RADIUS);
    bounce(body, nx, ny);
}

/// Keeps a tile inside the field, bouncing it off whichever edge it met.
fn collide_field(body: &mut Body, field: Rect) {
    if body.x - TILE_RADIUS < field.left {
        body.x = field.left + TILE_RADIUS;
        bounce(body, 1.0, 0.0);
    } else if body.x + TILE_RADIUS > field.right {
        body.x = field.right - TILE_RADIUS;
        bounce(body, -1.0, 0.0);
    }

    if body.y - TILE_RADIUS < field.top {
        body.y = field.top + TILE_RADIUS;
        bounce(body, 0.0, 1.0);
    } else if body.y + TILE_RADIUS > field.bottom {
        body.y = field.bottom - TILE_RADIUS;
        bounce(body, 0.0, -1.0);
    }
}

/// Advances every tile by `seconds`, resolving each kind of collision. A held
/// tile is still kept out of the block and inside the window, so dragging it
/// there leaves it at the edge until the pointer comes back.
pub fn step_bodies(bodies: &mut [Body], field: Rect, block: Rect, seconds: f64, dice: &mut Dice) {
    for body in bodies.iter_mut() {
        drift(body, seconds, dice);
    }

    for first in 0..bodies.len() {
        let (before, after) = bodies.split_at_mut(first + 1);
        for second in after {
            collide_bodies(&mut before[first], second);
        }
    }

    for body in bodies {
        collide_block(body, block);
        // The window's edges come last, so no push leaves a tile off screen.
        collide_field(body, field);
    }
}
