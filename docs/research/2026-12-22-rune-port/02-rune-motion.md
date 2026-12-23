# 02 - Motion: Rune cookbook and Kisa animation map

Date: 2026-12-22. Rune rev `d6b9a6262ee1b30900a6e5128bb5462831204e89`.

Paths:

- `K/` = `apps/desktop/src/renderer/src/` in this repository.
- `R/` = the Rune checkout, `/private/tmp/claude-501/s/128070062104/scratchpad/rune-src/`.
- `N/` = `apps/desktop/node_modules/`.

**None of the Rust below has been compiled or run.** Signatures were copied from Rune's source; the compositions were not tested. Points that need a test before being relied on are marked **[verify]** and collected in section 9.

## 1. Decisions

1. **Kisa has no springs, no stagger, no overshoot, no view transitions.** Every Motion animation goes through `easeInOut(duration)` (`K/lib/motion.ts:3-16`), and everything else is a CSS transition, a keyframe loop, or NumberFlow. Port tweens as tweens. Do not substitute Rune's default springs: the closest critically damped spring is still off by 11-13% of the travel at some point (section 2.4).
2. **CSS transitions and Motion tweens need two different Rune curves**, because they behave differently when interrupted. `Curve::tween_proportional` for CSS; `Curve::tween(..).merge().velocity(Velocity::Zero)` for Motion. A bare `Curve::tween` blends additively and matches neither.
3. **Rune animates by default, Kisa does not.** Every Rune element fades in over 0.3 s and out over 0.24 s unless told otherwise (`R/crates/rune-el/src/el/motion.rs:437-461`), and frames, offsets and colours change on springs. Neutralise this once at the root and open "islands" for the elements in section 6 (section 3).
4. **Own the reduced-motion policy; do not use Rune's.** Kisa has three modes (section 4). Rune's reduce mode turns instant-in-Kisa changes into 0.18 s fades and holds loops that Kisa keeps running. Call `cx.reduced_motion(false)` on every commit and apply Kisa's rules through `motion.rs`.
5. **Rows of the mail list are windowed by the app and placed with `offset`**, not by `virtual_rows`. Rune's virtual rows cannot glide to a new position on a chosen tween (section 5.8).
6. **Build Kisa's own popups, toasts and switch** on Rune primitives. The Kit's hard-code other scales and springs (section 5.5, 5.9).

## 2. Timing map

### 2.1 Curves

| Kisa source | Value | Rune |
| --- | --- | --- |
| Tailwind default (`transition-*` with no `ease-*`) and `ease-in-out` | `cubic-bezier(.4,0,.2,1)`, 150 ms default duration (`tailwindcss/theme.css:436,492-493`) | `Easing::cubic(0.4, 0.0, 0.2, 1.0)` |
| Tailwind `ease-out` | `cubic-bezier(0,0,.2,1)` (`theme.css:435`) | `Easing::cubic(0.0, 0.0, 0.2, 1.0)` |
| CSS keyword `ease-in-out`, as in `ease-[ease-in-out]`, and Motion `"easeInOut"` | `(.42,0,.58,1)` | `Easing::EASE_IN_OUT` (`R/crates/rune-motion/src/easing.rs:30`) |
| Motion `"easeOut"` | `(0,0,.58,1)` | `Easing::EASE_OUT` (`easing.rs:29`) |
| `animate-pulse` | `cubic-bezier(.4,0,.6,1)`, 2 s, opacity 1 → .5 → 1 | `Easing::cubic(0.4, 0.0, 0.6, 1.0)` in a `Sequence` |
| `animate-spin` | 1 s linear, infinite | `LoopSpec::rotation(1.0)` |

Traps:

- The Tailwind class `ease-in-out` is **not** the CSS keyword `ease-in-out`. The copy-code labels use the class (`K/components/mail/thread-item.tsx:89`); the sliding checkbox uses the keyword (`thread-item.tsx:205`).
- Rune's `Easing::EASE_OUT` is Motion's, not Tailwind's. Toasts and progress need the Tailwind one.
- `duration-100` changes the duration only; the curve stays `(.4,0,.2,1)`.

### 2.2 Signatures

```rust
// R/crates/rune-motion/src/curve.rs:23,33
pub const fn tween(duration: f32, easing: Easing) -> Curve
pub const fn tween_proportional(duration: f32, easing: Easing) -> Anim
// trait AnimExt, curve.rs:284-338
fn delay(self, seconds: f32) -> Anim
fn merge(self) -> Anim
fn proportional(self) -> Anim
fn velocity(self, velocity: Velocity) -> Anim
fn completion(self, token: u64) -> Anim
// easing.rs:41
pub const fn cubic(x1: f32, y1: f32, x2: f32, y2: f32) -> Easing
// spring.rs:46,130,164
pub const fn new(duration: f32, bounce: f32) -> Spring
pub fn from_stiffness_damping(stiffness: f32, damping: f32, mass: f32) -> Spring
pub const fn from_motion(visual_duration: f32, bounce: f32) -> Spring
```

All are re-exported from `rune` (`R/crates/rune/src/lib.rs:906-914`). `Anim::INSTANT` lands at once.

### 2.3 Interruption

|  | Reversed half way | Rune |
| --- | --- | --- |
| CSS transition | starts back at once from the current value; duration shortened to the part travelled | `Curve::tween_proportional(d, e)`. Algorithm in `R/crates/rune-motion/src/layer.rs:67-108`; test: reversing 30 ms into a 100 ms linear returns in 30 ms (`R/crates/rune-motion/tests/integration/proportional.rs`) |
| Motion tween | starts from the current value with zero velocity and takes the **full** duration | `Curve::tween(d, e).merge().velocity(Velocity::Zero)`. Lane choice in `R/crates/rune-motion/src/store/lanes.rs:15-75` |

### 2.4 Springs (for completeness)

Kisa uses none. If one is ever ported from Motion:

- `{ stiffness, damping, mass }` → `Spring::from_stiffness_damping(k, c, m)`
- `{ visualDuration, bounce }` → `Spring::from_motion(visual_duration, bounce)`, which is `Spring::new(1.2 * visual_duration, bounce)` (`spring.rs:164`)
- `Spring::new(d, b)`: ω = 2π/d, ζ = 1 − b for b ≥ 0 (`spring.rs:46`)

A few Rune setters take only a `Spring`: `El::motion`, state-driven colour changes, `icon_rotation`. If one cannot be avoided, the best critically damped fit to a tween of duration `d` (least maximum error, computed numerically here) is:

| Tween easing    | `Spring::new(_, 0.0)` duration | Max error |
| --------------- | ------------------------------ | --------- |
| `(.4,0,.2,1)`   | `1.337 * d`                    | 10.8%     |
| `(0,0,.2,1)`    | `0.722 * d`                    | 10.7%     |
| `(.42,0,.58,1)` | `1.653 * d`                    | 13.0%     |

## 3. Turning Rune's defaults off, and opening islands

What Rune does unasked:

| Default | Source |
| --- | --- |
| Every mounted element fades in 0.3 s, every removed one fades out 0.24 s | `R/crates/rune-el/src/el/motion.rs:437-461` |
| Layout frames, offset, scale and colours spring | `motion.rs:330-340` |
| Hover lands at once and fades out over 0.1 s | `R/crates/rune-el/src/el/visuals/motion.rs:453-466` |
| A commit no input caused (poll, timer, drag move) mounts and unmounts at once | `R/crates/rune-el/src/el/tx.rs:684-696` |

Root of every window:

```rust
cx.reduced_motion(false);                 // runtime/cx.rs:620. Kisa's policy is ours, see 4.
col().size_full()
    .instant_changes()                    // el/motion.rs:411
    .motion(Spring::NONE)                 // colours keep their springs under instant_changes
    .hover_motion_within(Anim::INSTANT, Anim::INSTANT) // visuals/motion.rs:467
    .child(page)
```

`instant_changes` lands layout, opacity, transforms, gained and lost children in the subtree. It explicitly does **not** stop colours, nor the element's own entrance and exit (`motion.rs:405-411`).

An animated element inside it:

```rust
el().key("island")
    .animated_changes()                   // motion.rs:415, stops the ancestor's instant_changes here
    .frame_motion(..).transition(..)      // its own motion
    .child(col().instant_changes().child(content)) // its content is instant again
```

Rules, checked in the runtime source (`R/crates/rune-runtime/src/runtime/commit/`):

- Never put `instant_changes()` and `animated_changes()` on one element: instant wins (`portal.rs:224-225`).
- A child enters instantly only when the parent **and** the child are instant (`apply.rs:399`); an `animated_changes()` child keeps its exit under an instant parent (`apply/exits.rs:290-294`, `apply/exits/retire.rs:563-568`; Rune's test `R/crates/rune/src/runtime/tests/no_motion.rs:82-125`).
- An absolutely placed `animated_changes()` child under an instant parent does animate its frame (`R/crates/rune/src/runtime/motion/landed_tests.rs:62-110`).
- Portalled overlays need the same root settings, as Kisa's own setting covers portals too (`K/assets/main.css:186-192`).

**Commits with no input.** Sync results, undo countdown, "Copied" reverting, toast timeouts and progress all come from `poll`. Rune cuts mounts and unmounts in those commits unless the handler calls `tx.animated()` (`tx.rs:693`). Call it in every poll branch that changes mail rows, toasts, pills or progress. Without it the mail list will look right when the user archives and wrong when the server does.

`poll` is a field of `AppSpec`: `pub poll: Option<fn(&mut S, f64, &mut Tx) -> bool>` (`R/crates/rune-host/src/app/spec.rs:46`), returning true when state changed.

## 4. The three modes

|  | Full | OS "reduce motion" | "Animations" setting off |
| --- | --- | --- | --- |
| Source | default | `MotionConfig reducedMotion="user"` | `K/components/settings/settings-general-page.tsx:66-79`, `K/state/app-settings.ts:79-98` |
| Mechanism |  | Motion's components take the reduced branch; CSS only where a class says `motion-reduce:` / `motion-safe:` | `.reduce-animations *` gets `animation: none !important; transition: none !important` (`K/assets/main.css:186-192`) **and** `reducedMotion="always"` (`K/components/animations-provider.tsx:8-20`) |
| Motion tweens (rows, sidebar, pills, picker) | run | instant, no fade | instant |
| Plain CSS transitions (buttons, popups, chevrons) | run | **still run** | instant |
| Classes marked `motion-reduce` | run | off or opacity only, per row in section 6 | instant |
| Spinners | spin | spin, except the five marked `motion-reduce:animate-none` | **stand still** |
| Pulse, AI button border | run | pulse runs; AI border stops | still |
| NumberFlow digits | roll | cut | cut |
| Scroll-edge fades | follow scroll | follow scroll | **absent** (they are scroll-driven CSS animations with an initial value of 0px) |
| Smooth scroll to a settings search result | smooth | instant | instant |
| Toast countdown bar | continuous | continuous | jumps once a second |

The same provider wraps the attachment preview (`K/attachment-preview/main.tsx:5`) and account setup (`K/account-setup/main.tsx:5`) windows.

```rust
// motion.rs - the only place that names a curve.
use rune::{Anim, AnimExt, Beat, Curve, Easing, LoopSpec, Sequence, Velocity};

pub const TW: Easing = Easing::cubic(0.4, 0.0, 0.2, 1.0);
pub const TW_OUT: Easing = Easing::cubic(0.0, 0.0, 0.2, 1.0);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode { Full, SystemReduced, Off }

#[derive(Clone, Copy)]
pub struct Motion { pub mode: Mode }

impl Motion {
    pub fn read(setting_on: bool, system_reduced: bool) -> Self {
        Self { mode: match (setting_on, system_reduced) {
            (false, _) => Mode::Off,
            (true, true) => Mode::SystemReduced,
            (true, false) => Mode::Full,
        } }
    }
    /// A CSS transition with no motion-reduce variant: runs under OS reduce.
    pub fn css(self, d: f32) -> Anim { self.css_with(d, TW) }
    pub fn css_with(self, d: f32, e: Easing) -> Anim {
        if self.mode == Mode::Off { Anim::INSTANT } else { Curve::tween_proportional(d, e) }
    }
    /// A CSS transition marked motion-reduce:transition-none, or motion-safe:.
    pub fn css_safe(self, d: f32, e: Easing) -> Anim {
        if self.mode == Mode::Full { Curve::tween_proportional(d, e) } else { Anim::INSTANT }
    }
    /// A motion/react tween (lib/motion.ts easeInOut).
    pub fn tween(self, d: f32) -> Anim { self.tween_with(d, Easing::EASE_IN_OUT) }
    pub fn tween_with(self, d: f32, e: Easing) -> Anim {
        if self.mode == Mode::Full {
            Curve::tween(d, e).merge().velocity(Velocity::Zero)
        } else { Anim::INSTANT }
    }
    /// None = draw the icon with no loop.
    pub fn spin(self) -> Option<LoopSpec> {
        (self.mode != Mode::Off).then(|| LoopSpec::rotation(1.0))
    }
    pub fn spin_safe(self) -> Option<LoopSpec> {
        (self.mode == Mode::Full).then(|| LoopSpec::rotation(1.0))
    }
    pub fn full(self) -> bool { self.mode == Mode::Full }
    pub fn off(self) -> bool { self.mode == Mode::Off }
}
```

`cx.system_reduced_motion()` (`R/crates/rune-el/src/runtime/cx.rs:685`) returns the host preference and is independent of the override made with `cx.reduced_motion(false)`.

When the user turns the setting off mid-flight, CSS cuts at once. Call `tx.settle()` in that handler so running tracks land.

## 5. Recipes

In every snippet `m` is the `Motion` above.

### 5.1 Presence (AnimatePresence, `data-starting-style`, `starting:`)

```rust
// R/crates/rune-el/src/el/motion.rs:461,482
pub fn transition(self, t: Transition) -> Self
pub fn transition_motion(self, enter: impl Into<Anim>, exit: impl Into<Anim>) -> Self
```

- Constructors: `Transition::{none, opacity, scale, scale_anchor, offset, move_edge, asymmetric, combined}` (`R/crates/rune-motion/src/transition.rs:244-332`).
- Default `pop_layout: true` equals `AnimatePresence mode="popLayout"`: a leaving element is out of flow at once.
- Leaving elements are inert, as Kisa's are.
- `Transition::offset` enters at **full opacity**; combine it with `Transition::opacity()` when Kisa fades too.
- **Every removal fades to 0** whatever is asked (`transition.rs:213-215`). All of Kisa's exits fade, so nothing is lost.
- Scale is clamped to 0.9-1.1 (`transition.rs:200`). Kisa's lowest is 0.95.
- Enter-only effects (`starting:`): `Transition::asymmetric(insertion, Transition::none())` plus `transition_motion(enter, Anim::INSTANT)`.
- `initial={false}`: an element present in the first commit of its parent appears whole. Where the parent itself mounts late, put `mount_whole()` (`motion.rs:436`) on it.
- When the reason for leaving decides how it leaves, set `child_exit(t)` and `child_exit_motion(anim)` on the **parent** in the removing commit (`R/crates/rune-el/src/el/child_exit.rs:17,44`). The leaving child itself is no longer built.

### 5.2 Height to and from auto

```rust
// R/crates/rune-el/src/el/layout/animated.rs:65
pub fn animated_height_auto(self, open: bool, anim: impl Into<Anim>) -> Self
```

Clips while moving, siblings reflow, reverses mid-flight, lands on mount. Kisa unmounts closed panels; here the panel stays built and `open` drives it. Mark the closed content `inert()` (`R/crates/rune-el/src/el/text/selection.rs:305`) so it cannot take focus.

### 5.3 Width

`animated_width(value: f32, anim)` (`animated.rs:31`) takes points only; there is no auto width. Measure natural width with `cx.layout_size("key")` (`R/crates/rune-el/src/runtime/layout_read/cx_reads.rs:58`) from an unclipped inner row and feed that number in.

`animated_width` and `animated_height*` run through the live-value path, not the frame spring. I found no test of them below an ancestor `instant_changes()`; put `animated_changes()` on the element. **[verify]**

### 5.4 Colours

- **Hover, focus and press colours** accept any `Anim`: `.hover_fill(c).hover_border(c).hover_motion(m.css(0.15), m.css(0.15))` (`visuals/interaction.rs:41,65`, `visuals/motion.rs:396`).
- **Colours that change with state** (checked, invalid, highlighted) follow only a `Spring` (`R/crates/rune-runtime/src/runtime/commit/apply.rs:379`). For the exact tween use a live colour:

```rust
// R/crates/rune-core/src/live.rs:341 and R/crates/rune-el/src/el.rs:666
pub fn smooth_with(&self, anim: impl Into<Anim>) -> Binding<T>
pub fn live_fill(self, value: impl Into<Binding<Color>>) -> Self

el().live_fill(state.track_fill.smooth_with(m.css(0.15)))   // Live<Color>, set() when state changes
```

- Or an overlay whose opacity changes, which needs no `Live` handle and is the better choice for list rows:

```rust
el().absolute(0.0, 0.0).size_full().fill(foreground)
    .opacity(k).opacity_motion(m.css(0.1))       // opacity_motion: el/motion.rs:392
```

- Kisa's `transition-colors` does not include `box-shadow`, so **focus rings snap** on inputs, selects and date pickers. On `transition-all` (button, switch track, badge) and `transition-shadow` (checkbox) the ring eases over 150 ms.

### 5.5 Popups: popover, select, combobox, trigger menu, date picker, tooltip

Kisa: opacity 0 ↔ 1 and scale .95 ↔ 1, 100 ms `(.4,0,.2,1)`, about the edge point facing the anchor (`--transform-origin`, `N/@ui-sdk/react/docs/styling-and-animation.md`). Rune's Kit popups hard-code scale .96 with a spring (`R/crates/rune-kit-core/src/overlays/`: `popover_widget.rs:641`, `overlay.rs:44,549`, `popup_list.rs:350`, `hover_card.rs:313`). Do not use them.

```rust
// same mapping as the Kit's private anchor_origin, rune-kit-core/src/overlays/overlay.rs:25-37
fn popup_origin(side: Side, align: Align) -> Vec2 {
    let along = match align { Align::Start => 0.0, Align::Center => 0.5, Align::End => 1.0 };
    match side {
        Side::Bottom => Vec2::new(along, 0.0),
        Side::Top => Vec2::new(along, 1.0),
        Side::Right => Vec2::new(0.0, along),
        Side::Left => Vec2::new(1.0, along),
    }
}
popup
    .anchored(anchor_key, side, align, gap)   // R/crates/rune-el/src/el/anchor.rs:107
    .animated_changes()
    .transition(Transition::scale_anchor(0.95, popup_origin(side, align))) // includes the fade
    .transition_motion(m.css(0.1), m.css(0.1))
```

`anchored` flips when there is no room. `cx.anchor_placement(key) -> Option<(Side, Align)>` (`R/crates/rune-el/src/runtime/layout_read.rs:453`) reports the side used, but it is known only after layout and is `#[doc(hidden)]`. On the first frame of a flipped popup the origin would be the wrong edge: a 2.5% shift for 100 ms. Decide the side from the anchor's window rect before mounting if that shows. **[verify]**

Centred dialogs: `Transition::scale(0.95)` with the same motion. Backdrop: `Transition::opacity()` with the same motion, `fill(black 80%)`, `backdrop_blur(4.0)`. Whether Rune's argument (a sigma) equals CSS `blur(4px)` in look was not compared. **[verify]**

**Menus and submenus have no animation at all** (`K/components/ui/menu.tsx:33`); neither do the command palette, tabs, or message accordion bodies (`K/components/mail/thread-message.tsx:129`).

### 5.6 Loops

```rust
// spinner
let icon = icon(LOADER).size(16.0, 16.0);
let icon = match m.spin() { Some(l) => icon.looping(l), None => icon };

// animate-pulse. LoopSpec::opacity uses EASE_IN_OUT, so spell out the CSS curve.
const PULSE: Easing = Easing::cubic(0.4, 0.0, 0.6, 1.0);
static BEATS: [Beat; 3] = [
    Beat::new(0.0),
    Beat::new(1.0).opacity(0.5).easing(PULSE),
    Beat::new(2.0).opacity(1.0).easing(PULSE),
];
dot.sequence(Sequence::new(&BEATS).repeating())   // R/crates/rune-motion/src/sequence.rs:65,115
```

- `Beat::easing` belongs to the segment **arriving** at that beat (`sequence.rs:4`).
- Dropping a loop from an element that stays cools it over 0.18 s (`looping.rs:496`). Kisa swaps icons, so give the spinning and still icon different keys.
- Rune's own `Spinner` (`R/crates/rune-kit-core/src/feedback.rs`) is a dot radar, not lucide's arc.

### 5.7 Rings and arcs

`canvas(shape).live_trim(..)` (`R/crates/rune-el/src/el.rs:660`), used the same way in `R/examples/motion-bento/src/tiles_top.rs:97-119`. `Shape::stroke_with(points, closed, width, cap, color)` is at `R/crates/rune-shape/src/lib.rs:232`.

```rust
fn ring(size: f32, r: f32, w: f32, cap: LineCap, c: Color) -> Shape {   // clockwise from 12 o'clock
    let pts: Vec<[f32; 2]> = (0..=96).map(|i| {
        let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * i as f32 / 96.0;
        [size / 2.0 + r * a.cos(), size / 2.0 + r * a.sin()]
    }).collect();
    Shape::new().stroke_with(pts, false, w, cap, c)
}
canvas(ring(size, r, w, cap, c)).size(size, size)
    .live_trim(state.ring.smooth_with(m.css_safe(0.3, TW_OUT)))  // Live<[f32; 2]>, set([0.0, fraction])
```

### 5.8 Mail list rows (shared layout: `layout="position"` + `layoutId`)

What Kisa does: rows are windowed in JS and absolutely placed at `top`. When rows are inserted, removed or reordered, survivors glide to their new `top` over 240 ms, new rows fade in and removed rows fade out in place over 160 ms (`K/components/mail/thread-item.tsx:359-383`).

What Rune's list does: in `virtual_rows` (`R/crates/rune-el/src/el/virtual_rows/builders.rs:103`) a row's y lands at once and only its height grows, on a spring (`R/crates/rune-runtime/src/runtime/commit/apply.rs:493-513`). `virtual_items` unmounts without an exit. Neither can look like Kisa.

Do what Kisa does. Place every row at layout (0, 0) and position it with `offset`, which moves it in paint and hit testing without touching its size (`R/crates/rune-el/src/el/motion.rs:341-355`; the doc comment names the reordered row as a use):

```rust
el().key("mail-rows").relative().w_full().h(total_height).instant_changes()
    .children(window.map(|row| {
        el().key(format!("mail-thread:{}:{}", row.account_id, row.thread_id))
            .absolute(0.0, 0.0).w_full().h(row.height)
            .animated_changes()
            .offset(0.0, row.top).offset_motion(m.tween(0.24))
            .transition(if m.full() { Transition::opacity() } else { Transition::none() })
            .transition_motion(m.tween(0.16), m.tween(0.16))
            .child(row_content.instant_changes())
    }))
```

- The key must hold the account id: two accounts can share a thread id.
- `offset` is preferred over `.absolute(0.0, top).frame_motion(..)` because `frame_motion` also eases width and height, while Kisa's `layout="position"` snaps them. With `frame_motion` the rows would lag behind a sidebar toggle.
- Everything that asks Rune where a row is by layout (scroll into view, `cx.layout_size` neighbours, off-screen culling) sees y = 0. Compute scroll targets from the app's own `top`. Check that a row far down is not culled. **[verify]**
- The scroll container needs overscan, as in Kisa. A row entering by scrolling also plays the 160 ms fade, in the overscan area, as Kisa's does.
- Rows arriving with the first page do not fade: `AnimatePresence initial={false}` (`K/components/mail/thread-list.tsx:806`). A list reset (new mailbox, new search) must not glide: change the key of `mail-rows` and use `tx.instant()`.
- Rune also has `matched(id)` (`motion.rs:557`) for a real shared-element flight between two places. Kisa never moves an element between parents, so nothing needs it. If one is ever wanted, `matched_motion(anim)` (`motion.rs:575`) takes a tween.

### 5.9 Toasts

Geometry from `K/components/ui/toast.tsx:36-43`: region 24 px from the right and bottom, 356 wide, at most window width − 48. For toast `i` (0 = front):

|  | Collapsed | Expanded |
| --- | --- | --- |
| y (from the bottom edge) | `-14 * i` | `-(sum of heights in front) - 14 * i` |
| scale | `1 - 0.05 * i` | `1` |
| height | front's height for `i > 0` | own height |

Region height is the front toast's; expanded, the full stack plus gaps. All of translate, scale, opacity and height run 400 ms `(0,0,.2,1)`. `R/examples/motion-bento/src/tiles_mid.rs` builds the same deck with the same 14 pt peek and .05 shrink.

```rust
let a = m.css_with(0.4, TW_OUT);
let travel = if m.full() { a } else { Anim::INSTANT };          // motion-reduce: only opacity eases
el().key(toast.key).pin(Some(0.0), None, Some(0.0), Some(0.0))   // layout/place.rs:408, left/top/right/bottom
    .paint_order(100 - i as i16)
    .animated_changes()
    .offset(swipe_x, y + swipe_y).offset_motion(if swiping { Anim::INSTANT } else { travel })
    .scale(scale).scale_motion(travel)
    .animated_height(height, travel)
    .transition(Transition::asymmetric(
        if i == 0 { Transition::offset(0.0, height) } else { Transition::opacity() },
        Transition::opacity()))
    .transition_motion(a, a)
```

Notes:

- The front toast enters from one full height below, **without** a fade (`data-starting-style:data-front:[--y:100%]`).
- Under OS reduce, the front toast appears in place: use `Transition::none()` for its insertion.
- Scale origin is the centre, as in CSS.
- New toasts come from `poll` as often as from input: `tx.animated()`.

Countdown (`toast.tsx:45-137`) runs on the wall clock, not the toast's pausable timer:

```rust
// once, when the toast is made. Tween: R/crates/rune-core/src/live.rs:18-39
let bar = Tween::<f32>::linear(elapsed_fraction, 1.0, remaining);
el().absolute(0.0, 0.0).size_full().fill(foreground_6)
    .origin(0.0, 0.5)
    .live_w_frac(&bar)                                     // el.rs:611
```

With the setting off, bind a `Live<f32>` and `snap()` it to the filled fraction once a second. The number is `ceil(seconds left)`; at 0 a 24 px spinner replaces it.

### 5.10 Rolling digits (NumberFlow)

NumberFlow moves digits with a 900 ms `linear(...)` curve and fades them over 450 ms ease-out (`number-flow@0.6.2/dist/lite.mjs`). That curve is a critically damped spring with ω = 10.3 rad/s to within 0.24% (fitted over its 90 points). Rune's `RollingText` uses ω = 10 / duration, so duration = .971:

```rust
// R/crates/rune-kit-core/src/containers/rolling_text.rs:86-189
RollingText::new("toast-seconds", seconds.to_string())
    .font(mono_22_medium_tabular).color(foreground)
    .duration(0.971)
    .cascade(Cascade::None)
    .reduced_motion(!m.full())
    .build(k)
```

Its value falls, so it rolls downwards, matching `trend={-1}`. Details of the digit fade differ slightly from NumberFlow's.

### 5.11 Scroll-edge fades

Kisa (`K/assets/utilities.css:105-243`): linear mask, edge fully transparent, width = `min(12% of the viewport, 40px)` × `ease-in-out(hidden / 96px)`, separately for each end.

Closest built-in: `scroll_fade(ScrollFade::feather(max))` (`R/crates/rune-el/src/el/scroll/fade.rs:106`): the same linear ramp, but width = the hidden distance, so it is full after 40 px instead of 96.

Recommendation: **ship `feather`** (one line, no view commits). The exact version is `clip_fade_linear(l, t, r, b)` (`visuals/paint.rs:330`) with widths computed from `on_scroll_offset` (`layout_watch.rs:739`), at the price of a commit per frame within 96 px of either end.

Setting off: no fade at all. Overrides to carry over:

| Where | Override |
| --- | --- |
| Thread list grouped by day (`thread-list.tsx:106-107`) | no top fade: `.end_only()` |
| Shortcuts page (`settings-shortcuts-page.tsx:289`) | top 8 px: `ScrollFade::feather(8.0).with_end(ScrollFade::feather(max))`; the end keeps the start's feather style (`fade.rs:54-72`) |
| App sidebar (`app-sidebar.tsx:135`) | 12 px both ends |
| Templates sidebar (`templates-sidebar.tsx:144`) | 12 px both ends |

### 5.12 Smooth scrolling

Only three places are smooth: settings search target, centred (`settings-search-target.tsx:55`); "manage labels" row (`K/components/mail/thread-labels.tsx:64-65`, block start); reply composer opening (`K/components/mail/thread-conversation.tsx:128-132`, block start). Everything else jumps: use the `_instant` variants.

`tx.scroll_to(key, x, y)` (`R/crates/rune-el/src/el/tx/scroll.rs:379`) glides on a .32 s critically damped spring. Chromium uses an eased curve whose duration depends on distance; I did not verify its constants. Use Rune's glide. `tx.scroll_center_in(scope, key)` (`scroll.rs:280`) covers the first case.

Only the settings search checks Kisa's setting and OS reduce (`settings-search-target.tsx:28-30`) and then jumps; the other two pass `behavior: "smooth"` unconditionally, so the setting does not affect them. Since `cx.reduced_motion(false)` is set, Rune will not cut them either.

### 5.13 Running a simulation (provider tiles)

`poll` steps the physics and writes `Live` values, so the view is not rebuilt. The pattern is used in `R/examples/shelf-bench/src/main.rs:164-371`.

```rust
fn step_tiles(s: &mut Setup, now: f64, tx: &mut Tx) -> bool {
    let dt = ((now - s.last) as f32).min(1.0 / 30.0);
    s.last = now;
    step_bodies(&mut s.bodies, s.field, s.block, dt);
    for (b, t) in s.bodies.iter().zip(&s.tiles) {
        t.pos.snap([b.x - 32.0, b.y - 32.0]);      // Live<[f32; 2]>
        t.angle.snap(b.angle.to_radians());        // Live<f32>; Kisa's angles are degrees
    }
    tx.wake_after(Duration::ZERO);                 // next frame, tx.rs:409
    false                                          // no view commit
}
```

Stop calling `wake_after` when the window is hidden, narrower than Tailwind's `lg` (1024 px), or not in `Mode::Full`.

## 6. Inventory

Every animation in the renderer. "TW" = 150 ms `(.4,0,.2,1)`. "Int." = when interrupted: **P** = CSS proportional reversal, **R** = restarts at full duration. Every row is instant with the setting off, and exits reverse the entrance, unless stated. The code column gives what goes inside the pattern of section 3.

### 6.1 Mail list

| # | Element, `file:line` | Trigger | Property, from → to | Timing | Int. | OS reduce | Rune |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | Thread row, `K/components/mail/thread-item.tsx:359-383` | row added / removed | opacity 0 ↔ 1 | .16 s easeInOut | R | none | 5.8 |
| 2 | Same | list changes | y | .24 s easeInOut | R | none | 5.8 |
| 3 | Scheduled row, `K/routes/scheduled/-components/scheduled-mail-row.tsx:183-201` | as 1, 2 | as 1, 2 | as 1, 2 | R | none | 5.8, key `scheduled-mail:<key>` |
| 4 | Row content making room for actions, `K/components/mail/mail-row.tsx:60-66` | hover, or selected with nothing checked (`thread-item.tsx:351-352`) | right margin 0 ↔ 48 px × columns | .26 s easeInOut | R | none | `on_hover_change` sets state; content `.animated_changes().animated_width(row_w - actions_w, m.tween(0.26))` |
| 5 | Actions, `mail-row.tsx:118-124` | as 4 | opacity 0 ↔ 1 | .18 s easeInOut, delay .05 s both ways | R | none | `.opacity(k).opacity_motion(m.tween(0.18).delay(0.05))`, `.inert()` when hidden |
| 6 | Row background, `mail-row.tsx:46-50`, `K/components/ui/item.tsx:41` | hover / selected / checked | foreground 4 / 7 / 10% | .1 s `(.4,0,.2,1)` | P | runs | overlay, 5.4: `.opacity(k).opacity_motion(m.css(0.1))` |
| 7 | Sender slides for the checkbox, `thread-item.tsx:201-240` | row active or checked | x −24 ↔ 0 | .26 s `(.42,0,.58,1)` | P | none | `.offset(x, 0.0).offset_motion(m.css_safe(0.26, Easing::EASE_IN_OUT))` |
| 8 | The checkbox itself, same | same | opacity 0 ↔ 1 | same | P | none | `.opacity(k).opacity_motion(m.css_safe(0.26, Easing::EASE_IN_OUT))` |
| 9 | "Copy code" label, `thread-item.tsx:88-160` | copied; reverts after 1 s, a second copy restarts the wait | opacity 1 → 0, y 0 → −4, scale 1 → .95 | TW | P | opacity only | `.opacity(o).opacity_motion(m.css(0.15))`, `.offset(0.0, y).offset_motion(m.css(0.15))`, `.scale(k).scale_motion(m.css(0.15))`. Under OS reduce keep y = 0 and k = 1 (the classes are `motion-safe:`), or the label jumps while it fades |
| 10 | "Copied" label, same | same | opacity 0 → 1, y 4 → 0, scale .95 → 1 | TW | P | opacity only | as 9; the revert comes from `poll` |
| 11 | Selection bar, `K/components/mail/thread-selection-bar.tsx:230-248` | first / last check | opacity 0 ↔ 1, y 12 ↔ 0 | .2 s Motion easeOut | R | none | `Transition::offset(0.0, 12.0).combined(Transition::opacity())`, motion `m.tween_with(0.2, Easing::EASE_OUT)`; blur 24 px |
| 12 | List scrollbar, `K/components/ui/scroll-area.tsx:35` | scroll / hover | opacity 0 ↔ 1 | in .1 s, out .2 s, TW curve | P | runs | `.opacity(k).opacity_motion(if on { m.css(0.1) } else { m.css(0.2) })` |
| 13 | Scrollbar thumb, `scroll-area.tsx:50` | hover / drag | foreground 25 → 40% | TW | P | runs | `hover_fill` + `hover_motion` |

The selected row's 2 px bar appears at once (`mail-row.tsx`). The day heading does not animate (`K/mail/thread-day-headings.ts:48-77`).

### 6.2 Reading and writing

| # | Element, `file:line` | Trigger | Property, from → to | Timing | Int. | OS reduce | Rune |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 14 | Pending conversation, `K/components/mail/thread-view.tsx:43` | still loading after .2 s | opacity 0 → 1, **no exit** | TW, delay .2 s | - | runs | `.transition(Transition::asymmetric(Transition::opacity(), Transition::none())).transition_motion(m.css(0.15), Anim::INSTANT).enter_delay(0.2)`. Off: shown at once, with no delay |
| 15 | Message selected bar, `K/components/mail/thread-message.tsx:114` | selected, more than one message | opacity 0 ↔ 1 | TW | P | runs | `.opacity_motion(m.css(0.15))` |
| 16 | Header chevron, `K/components/mail/message-header.tsx:72` | details open | rotate 0 ↔ 180° | TW | P | runs | `.rotate(PI * k).rotate_motion(m.css(0.15))` |
| 17 | Header colours, `message-header.tsx:36,50` | hover / focus | colour | TW | P | runs | 5.4 |
| 18 | Address copy icon, `K/components/mail/copy-email-button.tsx:43` | hover / focus | opacity 0 ↔ 1 | TW | P | runs | parent `.key(k).hover_group_pointer()`; icon `.group_opacity(0.0, 1.0).group_focus_within(k).group_motion(m.css(0.15), m.css(0.15))` |
| 19 | Address pill colours, `copy-email-button.tsx:28` | hover / focus | fill, text | TW | P | runs | 5.4 |
| 20 | Label badge remove button, `K/components/mail/mail-label-badge.tsx:75` | badge hover, focus, or removing | width 0 ↔ 12, left margin 0 ↔ 2, opacity 0 ↔ 1 | TW | P | runs | `on_hover_change` state; `.animated_width(w, m.css(0.15))` on a clip holding margin + button (0 ↔ 14), `.opacity_motion(m.css(0.15))`. The badge's `gap-0 hover:pr-1` (`:45`) is not in `transition-[width,margin,opacity]`, but the badge itself is `transition-all`, so padding eases too: include it in the width |
| 21 | Attachment pills, `K/components/mail/outgoing-attachments.tsx:111-125` | added / removed | opacity 0, scale .96, x −4 ↔ 1, 1, 0; neighbours glide | .16 s easeInOut | R | none | `Transition::scale(0.96).combined(Transition::offset(-4.0, 0.0))`, `m.tween(0.16)` for presence and `.frame_motion(m.tween(0.16))`. First pills appear whole |
| 22 | Clean-draft pills, `K/components/mail/clean-draft-history-strip.tsx:52-70` | same | same | same | R | none | as 21, but the first pills **do** animate |
| 23 | File-drop overlay, `K/components/mail/new-message-shell.tsx:129-137` | files dragged over | opacity 0 ↔ 1 | .15 s easeInOut | R | none | `Transition::opacity()`, `m.tween(0.15)` |
| 24 | Remove signature, `K/components/mail/composer-signature-block.tsx:76` | section hover / focus within | opacity 0 ↔ 1 | TW | P | runs | as 18 |
| 25 | AI button border, `K/components/ui/button.tsx:9` | always while shown | conic gradient turning | 5 s linear loop | - | stops | clipped back layer `.conic_gradient([0.5, 0.5], 0.0, stops).looping(LoopSpec::conic_angle(5.0))`, card inset 1 px on top. `conic_gradient`: `visuals/paint.rs:181` |
| 26 | AI button glow, same | hover | shadow 8 px primary 8% → 12 px primary 14% | TW | P | runs | second shadow layer behind, `.group_opacity(0.0, 1.0).group_motion(..)` |

### 6.3 Shell

| # | Element, `file:line` | Trigger | Property, from → to | Timing | Int. | OS reduce | Rune |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 27 | Sidebar, `K/components/shell/sidebar/sidebar-frame.tsx:118-147` | toggle only; resizing and double-click snap | width w ↔ 0; the panel inside keeps its width and is pushed out to the left | .2 s easeInOut | R | none | `.animated_changes().clip().animated_width(if open { w } else { 0.0 }, if toggling { m.tween(0.2) } else { Anim::INSTANT })`, child fixed width aligned to the end, `.instant_changes()` |
| 28 | Splitter line (unmounted at once when the sidebar closes), `sidebar-frame.tsx:154` | hover, drag, focus | opacity 0 ↔ 1 | TW; hover-in delayed .15 s, drag / focus / leave not | P | runs | `.group_opacity(0.0, 1.0).group_motion(m.css(0.15).delay(0.15), m.css(0.15))`; drag and focus show a second copy of the line on `.opacity_motion(m.css(0.15))` |
| 29 | Account rows on reorder, `K/components/shell/sidebar/sidebar-account-row.tsx:174-187` | another row dragged past | y | .2 s easeInOut | R | none | rows as in 5.8: `.offset(0.0, y).offset_motion(m.tween(0.2))`. Dragged row: `Anim::INSTANT` and `.raise()`. **The drag's Move handler must call `tx.animated()`** (`handlers/press_drag.rs:216-221`) |
| 30 | Disclosure chevron, `K/components/shell/sidebar/sidebar-row.tsx:184` | expanded | rotate 0 ↔ 90° | TW | P | runs | as 16 with `FRAC_PI_2` |
| 31 | Disclosure panel, `sidebar-row.tsx:197` | expanded | height 0 ↔ auto | TW | P | none | `.animated_changes().animated_height_auto(open, m.css_safe(0.15, TW))`; keep the 2 px inner padding so focus rings are not clipped |
| 32 | Shortcut hint, `sidebar-row.tsx:96` | modifier held | opacity 0 → 1, **no exit** | TW | - | none | asymmetric as 14, no delay, `m.css_safe(0.15, TW)` |
| 33 | Update ring, `K/components/updates/sidebar-update-button.tsx:19-47` | download progress | arc 0 → fraction | .3 s `(0,0,.2,1)` | P | none | 5.7: r 14, width 1.5, `LineCap::Round`, track at 20% |
| 34 | Update check icon, `sidebar-update-button.tsx:92` | checking | rotation | 1 s linear | - | stops | `m.spin_safe()` |
| 35 | Breadcrumb links, `K/components/ui/breadcrumb.tsx:54`, `K/components/mail/mailbox-breadcrumb.tsx:27`; new message titlebar, `K/components/mail/new-message/new-message-titlebar.tsx:78` | hover | colour | TW | P | runs | 5.4 |

### 6.4 Controls

| # | Element, `file:line` | Trigger | Property, from → to | Timing | Int. | OS reduce | Rune |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 36 | Button, `K/components/ui/button.tsx:13` | hover, focus, disabled | all: fill, text, border, ring, opacity | TW | P | runs | `.hover_fill(..).hover_motion(m.css(0.15), m.css(0.15))`, `.opacity_motion(m.css(0.15))` |
| 37 | Button press, same | pressed, not a menu trigger; list-row buttons opt out | scale 1 ↔ .97 | TW | P | runs | `.press_scale(0.97).press_motion(m.css(0.15), m.css(0.15))` (`interaction.rs:160`, `visuals/motion.rs:439`) |
| 38 | Switch track, `K/components/ui/switch.tsx:16` | checked | fill | TW | P | runs | `live_fill`, 5.4 |
| 39 | Switch thumb, `switch.tsx:21` | checked | x 0 ↔ 12 | TW | P | runs | `.offset(x, 0.0).offset_motion(m.css(0.15))` |
| 40 | Checkbox ring, `K/components/ui/checkbox.tsx:20,25` | focus | ring | TW | P | runs | Fill and check mark are instant |
| 41 | Badge, `K/components/ui/badge.tsx:9` | hover | all | TW | P | runs | 5.4 |
| 42 | Fields, `K/components/ui/`: `input.tsx:7,12`, `input-group.tsx:20`, `textarea.tsx:13`, `time-input.tsx:10`, `date-picker.tsx:41`, `select.tsx:30` | hover, focus, invalid | fill, border, text; ring snaps | TW | P | runs | 5.4 |
| 43 | Drop targets, `K/components/file-selection-row.tsx:39`, `K/components/settings/email-signature-dialog.tsx:200` | files dragged over | fill, border | TW | P | runs | `live_fill` |
| 44 | Settings row, `K/components/ui/settings.tsx:115` | search highlight, hover | fill | **.3 s** TW curve | P | runs | overlay as 6, `m.css(0.3)` |
| 45 | Progress bar, `K/components/ui/progress.tsx:45` | value | width | TW | P | runs | `.origin(0.0, 0.5).live_w_frac(live.smooth_with(m.css(0.15)))` |
| 46 | Progress bar, indeterminate, same | no value | opacity 1 → .5 → 1 | pulse | - | runs | 5.6 |
| 47 | Progress ring, `progress.tsx:19,72-98` | value | arc from 12 o'clock | .3 s `(0,0,.2,1)` | P | none | 5.7: size 16, thickness ≈ 3.2 (masked from 60-62% of the radius), `LineCap::Butt`, track 25% |
| 48 | Progress ring, indeterminate, `progress.tsx:93` | no value | 25% arc turning | 1 s linear | - | runs | trim `[0.0, 0.25]` + `m.spin()` |

### 6.5 Overlays

| # | Element, `file:line` | Trigger | Property, from → to | Timing | Int. | OS reduce | Rune |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 49 | Popover, select, combobox, trigger menu, date picker: `K/components/ui/popover.tsx:48`, `select.tsx:69`, `combobox.tsx:93`, `trigger-menu.tsx:33`, `date-picker.tsx:102` | open / close | opacity 0, scale .95 ↔ 1 | .1 s TW curve | P | runs | 5.5 |
| 50 | Tooltip, `tooltip.tsx:102` | hover | same | same | P | runs | 5.5, but **instant** when moving between tooltips (`data-instant`) and when closed by pressing the trigger (`tooltip.tsx:58-64`): parent `.child_exit(Transition::none()).child_exit_motion(Anim::INSTANT)` in that commit |
| 51 | Dialog, alert dialog, `dialog.tsx:53`, `alert-dialog.tsx:49` | open / close | same, about the centre | same | P | runs | `Transition::scale(0.95)`, `m.css(0.1)` |
| 52 | Backdrops, `dialog.tsx:30`, `alert-dialog.tsx:32` | open / close | opacity 0 ↔ 1 | same | P | runs | `Transition::opacity()`, `m.css(0.1)` |
| 53 | Toast, `toast.tsx:36-43` | shown, stacked, expanded, removed | y, scale, opacity, height | .4 s `(0,0,.2,1)` | P | opacity only | 5.9 |
| 54 | Toast countdown bar, `toast.tsx:109-116`, `K/assets/main.css:203-210` | time | scaleX → 1 | linear | - | runs | 5.9 |
| 55 | Toast seconds, `toast.tsx:117-134` | each second | digit roll | .9 s | - | cut | 5.10 |

### 6.6 Accounts and setup

| # | Element, `file:line` | Trigger | Property, from → to | Timing | Int. | OS reduce | Rune |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 56 | Account picker label, `K/components/accounts/account-picker.tsx:101-111` | becomes active | width 0 ↔ auto, opacity 0 ↔ 1 | .22 s easeInOut | R | none | 5.3 with measured width, `m.tween(0.22)` on `animated_width` and `opacity_motion` |
| 57 | Setup alerts, `K/account-setup/account-setup-app.tsx:82` | appears | opacity 0 → 1, y 4 → 0, no exit | TW | - | opacity only | asymmetric as 14, insertion `Transition::offset(0.0, 4.0).combined(Transition::opacity())`; OS reduce: `Transition::opacity()` |
| 58 | Setup step, `account-setup-app.tsx:87,89` | next / back | opacity 0 → 1, x +8 (next) or −8 (back) → 0, no exit | TW | - | opacity only | as 57 with `offset(±8.0, 0.0)` |
| 59 | Provider tiles appear, `K/components/accounts/floating-provider-icons.tsx` | placed | opacity 0 → 1 | .4 s easeInOut | R | instant | `Transition::opacity()`, `m.tween(0.4)` |
| 60 | Tiles drift, `K/components/accounts/provider-tile-physics.ts` | every frame | position, tilt | simulation | - | scattered, still | 5.13 |
| 61 | Tile hover / hold, `floating-provider-icons.tsx` | pointer | scale 1.05 / 1.1 | .15 s easeInOut | R | instant | state from `on_hover_change` and the drag; `.scale(k).scale_motion(m.tween(0.15))`. `press_scale` multiplies with `hover_scale`, which would give 1.155 |
| 62 | Tile boop, same | pressed and released within 4 px | logo rotates 0, −14, 10, 0° and scales 1, .8, 1.12, 1 | .45 s, easeInOut per segment | restarts | not playable | below |

```rust
const D: f32 = std::f32::consts::PI / 180.0;
static SQUISH: [Beat; 4] = [                       // Beat::new defaults to EASE_IN_OUT
    Beat::new(0.0),
    Beat::new(0.15).scale(0.8).rotate(-14.0 * D),
    Beat::new(0.30).scale(1.12).rotate(10.0 * D),
    Beat::new(0.45),
];
logo.key(format!("logo:{}", tile.boops))           // a one-shot replays only under a new key
    .transition(Transition::none())
    .sequence(Sequence::new(&SQUISH).release())
```

Port `provider-tile-physics.ts` line for line; it has no dependencies. Constants: `TILE_RADIUS` 34, cruise 18 px/s, speed settle 1.2/s, heading wander .8 rad/s, restitution .9, boop 320 px/s and ±240°/s, maximum flick 1400 px/s, held settle 12/s, spin from glance .6, spin settle 1.5/s, tilt settle .4/s. In the component: tile 64 px, field inset 16 px (48 at the top), block margin 12 px, step capped at 1/30 s, drag threshold 4 px, flick measured over 80 ms. Step order: drift all, collide pairs, then per body block before field.

### 6.7 Spinners

All 1 s linear, lucide `LoaderCircle` / `Loader2`.

- `m.spin()` (keep turning under OS reduce): `K/components/ui/spinner.tsx:16`, `toast.tsx:130,163`, `file-selection-row.tsx:52`, `settings/settings-ai-page.tsx:109`, `settings-account-reindex-row.tsx:133`, `settings-data-page.tsx:137`, `settings-database-pending-import-row.tsx:75,89`, `settings-account-disconnect-row.tsx:117`, `signature-image-editor.tsx:70`, `settings-update-row.tsx:51`, `settings-account-labels-row.tsx:233`, `mail/mail-label-badge.tsx:90`, `clean-draft-history-strip.tsx:80`, `label-dialog.tsx:219`, `ai-composer-button.tsx:63`, `reply-area/index.tsx:285`.
- `m.spin_safe()` (stop): `K/routes/templates/-components/templates-titlebar.tsx:92`, `templates-sidebar.tsx:54`, `K/routes/scheduled/route.tsx:150`, `scheduled-mail-row.tsx:72`, row 34.
- Pulse: loading dot, `K/components/settings/ai-provider-row.tsx:163` (5.6).

## 7. What must stay instant

Rune would animate these if section 3 is not applied:

- Menus, submenus, context menus, command palette, tabs, route changes, message bodies opening and closing.
- The first page of a list, and switching mailbox, account or search.
- The app-closing overlay (`K/components/shell/app-closing-overlay.tsx`), which only holds a spinner.
- The attachment tray itself; only its pills move.
- Sidebar resizing, window resizing, dragged rows.
- Checkbox fill, radio and check marks.

Written in Kisa's source but without visible effect, so do not port: `AnimatePresence` around the router (`K/app.tsx:2,14`) and `scroll-smooth` on containers that do not scroll (`K/components/shell/app-shell.tsx:128`, `K/routes/__root.tsx:38`).

## 8. Checking the result

1. **Unit tests of `motion.rs`**: 3 modes × each helper. This is where a wrong mode would spread furthest.
2. **`rune::motion_gate`** (`R/crates/rune-devtools/src/motion_gate/`): `gate_rows(cells, allow)` (`gate.rs:255`) and `check(rec)` (`check.rs:199`) report pops, cut exits, jumps and stalls. Its defaults treat some of Kisa's design (instant menus, enter-only effects) as faults, so mark those with `El::motion_intent(..)` (`el/motion.rs:330`) or an allow row.
3. **`R/scripts/motion-audit/run.sh`** records headless traces at 120 fps; its README lists the findings and the `"expect": "instant" | "follow" | "smooth"` assertions.
4. **Side by side with Electron**: `bun run --cwd apps/desktop dev:demo` uses sample mail and in-memory servers. Record both apps doing the same steps and compare frames at 0, 25, 50, 75 and 100% of each duration.

First prototypes, in order, since the rest depends on them: root + island (section 3); mail rows with a removal from `poll` (5.8); `animated_height_auto` inside an instant root (5.2).

## 9. Gaps and open points

| # | Severity | Point | Proposal |
| --- | --- | --- | --- |
| G1 | major | `virtual_rows` cannot glide rows on a tween | App-windowed rows placed with `offset` (5.8). Prototype first: culling, hit testing and accessibility of rows whose layout position is 0 |
| G2 | major | Rune fades and springs everything by default, and cuts mounts in commits without input | Root and island pattern, `tx.animated()` in `poll`, a motion-gate suite |
| G3 | major | Rune's reduce mode matches neither of Kisa's | `cx.reduced_motion(false)` and the `Motion` policy |
| G4 | major | Kit popups, toasts and switch have other motion | Own components on Rune primitives |
| G5 | major | Nothing here was compiled | Budget for a prototype of section 3 and 5.8 before the views are written |
| G6 | minor | State-driven colours follow only springs | `live_fill(.. smooth_with ..)` or an opacity overlay |
| G7 | minor | `animated_width` / `animated_height*` under `instant_changes` untested | `animated_changes()` on the element, and a test |
| G8 | minor | No animated auto width | Measure, then animate points; two uses (rows 20, 56) |
| G9 | minor | Scroll fades fill after 40 px instead of 96 | Accept `ScrollFade::feather` |
| G10 | minor | Smooth-scroll curve differs from Chromium's | Accept Rune's .32 s glide |
| G11 | minor | NumberFlow's digit fade is not exactly reproduced | Accept `RollingText` at `duration(0.971)` |
| G12 | minor | Whether a focus ring can ease (rows 36, 38, 40, 41) was not investigated | Let it snap, or draw the ring as an overlay with `opacity_motion` |
| G13 | minor | Origin of a popup that flips is known only after layout | Choose the side before mounting |
| G14 | minor | Backdrop blur units not compared visually | Compare screenshots at 4 and 24 px |
