# Rune cookbook: layout, styling and text

Reference: Rune rev `d6b9a6262ee1b30900a6e5128bb5462831204e89`. Path prefixes used below:

- `R/` = the Rune checkout; `el/` = `R/crates/rune-el/src/el/`.
- `K/` = `apps/desktop/src/renderer/src/`.
- Full signature lists with file:line: `R/docs/api-index.md` (El, Cx, Tx, App) and `R/docs/kit-api-index.md` (`rune-headless` from line 15, `rune-kit-core` from line 4890).

**[run]** marks what was compiled and run headless against this revision (Kisa's real Geist files, 2x, dark and light). To look at any view without a window: `<app> --snap out.png [--scene NAME] [--script FILE.json --at SECONDS]` (`R/crates/rune/README.md:438-454`). Everything else was read from source only. No side-by-side comparison with the Electron app was made.

## 1. Decisions

1. Build a `kisa-ui` module: `rune` primitives for looks, `rune-headless` for behaviour (roles, keys, roving focus, placement). `rune-headless` draws no chrome; the caller supplies the `El` (`R/crates/rune-headless/src/lib.rs:1-12`). Take almost nothing styled from `rune-kit` (section 13).
2. Put `.instant_changes().motion(Spring::NONE)` on the root of every window. Rune animates every layout change, colour change, mount and unmount by default; the web app animates none unless it says so. Opt in per element with `.animated_changes()`. **[run]**
3. 1 CSS px = 1 Rune point. Keep Kisa's numbers as they are, including fractional ones such as radius 10.56 and line height 19.5.
4. Carry CSS alphas over 1:1. `App::srgb_blend` is on by default and composites in gamma space as CSS does (`R/crates/rune-host/src/app/options.rs`, `srgb_blend`). Do not use `rune::tok::theme` colours: their alphas are tuned for linear blending (`R/crates/rune-core/src/tok.rs`, doc on `Theme`).
5. Ship the existing Geist woff2 subsets, enable cargo feature `woff2`, use `FontSmoothing::Off` in the main window.

## 2. App and window setup **[run]**

```toml
rune = { git = "https://github.com/anomalyco/rune", rev = "d6b9a6262ee1b30900a6e5128bb5462831204e89", features = [
  "woff2",
] }
rune-headless = { git = "…", rev = "…" }
rune-motion = { git = "…", rev = "…" }
```

`woff2` is not a default feature (`R/crates/rune/Cargo.toml:10`, `:254`). To resolve offline, start from Rune's own `Cargo.lock`: a fresh resolve failed here because `pin-project-lite 0.2.17`, which another lockfile pinned, is yanked. Toolchain is 1.99.1 (`R/rust-toolchain.toml`).

```rust
static FONTS: &[&[u8]] = &[ include_bytes!("../assets/geist-latin-wght-normal.woff2"), /* every subset */ ];

fn spec() -> AppSpec<S> {
    AppSpec { fonts: FONTS, families: ("Geist", "Geist Mono, ui-monospace"),
        ..AppSpec::new("Kisa", (640.0, 480.0), S::default, view) }
}
App::new(spec()).font_smoothing(FontSmoothing::Off).color_scheme(ColorScheme::Dark).run();
```

`AppSpec` fields: `R/crates/rune-host/src/app/spec.rs:9`. `fonts` replaces the built-in Inter.

At the top of every window's view (these are per commit, so call them on every run):

```rust
cx.foreground(t.foreground);             // CSS `color` on body   rune-el/src/runtime/cx.rs:422
cx.focus_ring(2.0, 0.0, t.ring);         // app-wide ring         cx.rs:428
cx.help_look(kisa_tooltip(&t));          // section 8             cx.rs:433
cx.reduced_motion(s.reduce_animations);  // Kisa's setting        cx.rs:620

col().w_full().h_full().fill(t.background)
    .instant_changes()        // el/motion.rs:411
    .motion(Spring::NONE)     // el/motion.rs:340, inherited
```

Pass `cx.reduced_motion(true)` only when Kisa's setting is on; otherwise leave it uncalled so the OS preference applies. Check that against the Electron behaviour: `.reduce-animations` in `K/assets/main.css` is a class Kisa sets itself.

Measured effect of the two root calls, one frame (1/60 s) after a state change **[run]**:

|  | width 20 to 100 | new child's opacity |
| --- | --- | --- |
| Rune default | 23.9 (81.4 after 8 frames) | 0.05 (0.77 after 8 frames) |
| with the root recipe | 100 | 1.0 |
| `.animated_changes()` child, 100 ms tween | 26.8, done at 100 ms | 0.09, done at 100 ms; exits over 100 ms too |

A `.transition(…)` below an `instant_changes` ancestor does **not** play unless the element also has `.animated_changes()` (`el/motion.rs`, just below `instant_changes`). This is the easiest animation to lose silently. **[run]**

## 3. Differences from CSS that bite

| CSS / Tailwind | Rune | Do |
| --- | --- | --- |
| `flex-shrink: 1` | default **0** (`R/crates/rune-layout/src/style/mod.rs:127-146`) | `.shrink()` where the web relied on shrinking (`el/layout/place.rs:187`); it also drops automatic min-width to 0 |
| `position: static` | always relative | the nearest parent is always the containing block; put the absolute child under the right one |
| block flow | everything is flex | `col()`, `row()`; `el()` is a plain box |
| text wraps | one line until `.wrap()` (`el/text/wrap.rs:38`) | add `.wrap()` to every paragraph |
| border takes layout space | takes none (`el/visuals/paint.rs:18`) | `.border_layout()` (`paint.rs:59`), or add the width to padding. Buttons, inputs and switches in Kisa have a 1px transparent border: with a fixed height only horizontal padding changes |
| `margin: auto` | none | `spacer()` or `.justify_*` |
| `calc()`, `clamp()`, `vh`, breakpoints | none | compute in Rust from `cx.window_size() -> (f32, f32)` (`rune-el/src/runtime/cx/window.rs:168`) |
| `translate(-50%, -50%)` | none | a full-size `.center()` wrapper, or compute from known size |
| line height `normal` | 0 means 1.25 x size (`tok.rs`, `line_px`) | always set `.lh(px)` |
| `letter-spacing` in em | **points** (`TextStyle::tracking`) | multiply by size |
| `opacity` on `Color` | `Color::alpha(a)` **replaces** alpha (`R/crates/rune-core/src/color.rs:338`) | `c.alpha(c.a * 0.4)` for `/40`; matters for dark `border` (5%) and `input` (15%) |
| hover is instant both ways | enter instant, exit 0.1 s ease-out | set `.hover_motion(…)` always (section 7) |
| Return presses a focused button | only Space | `rune_headless::Button` handles Return by default (`rune-headless/src/controls.rs`, `press_on_return`) |
| cursor pointer on `<a>` | links show a hand; buttons keep the arrow | same as Kisa (buttons use the default cursor) |

Also from `R/REACT.md` ("React habits that bite"): a growing scroll container needs `.min_h(0.0)` on each intermediate column; duplicate sibling keys get renamed; a focused text field takes keys before `.on_key`.

## 4. Layout

Constructors (`R/crates/rune-el/src/el.rs`): `text` :60, `row()` :449, `col()` :454, `el()` :460, `spacer()` :466, `rich` :489, `icon` :507; `.key` :687, `.child` :707, `.children` :720.

**Flex** (`el/layout/spacing.rs`): `grow(1.0)` :21 (= `flex: 1 1 0`: sets basis 0 and allows shrinking), `gap` :30, `gaps(row, column)` :122, `flex_wrap` :43, `items_start/end/center/stretch/baseline` :45-58, `self_*` :60-87, `justify_*` :39-91, `center()` :34 (both axes), `flex_basis` :97, `flex_basis_frac` :104.

**Padding, margin** (same file): `padding` :22, `px py pt pb pl pr` :23-27, :156; `ml mr` :28-29, `mx my mt mb` :151-155. `-mx-1` = `.mx(-4.0)`: it compiles, but its layout was not checked.

**Size**: `w h size` (`el/layout.rs:287-289`), `w_full` :296, `w_frac(0.4)` :298, `w_fit` :319, `h_full` :320, `h_frac` :337, `aspect_ratio` :294; `min_w` / `max_w` / `min_h` / `max_h` with `_frac` and `_full` forms (`el/layout/spacing.rs:108-149`).

**Grid**: `grid_columns(&[GridTrack])` (`el/layout/place.rs:319`), `grid_rows` :339, `equal_columns(n)` :484, `grid_place(col, cols, row, rows)` :494, `justify_items` :364, `auto_fit_columns` :226. Tracks (`el/layout.rs:478-504`): `GridTrack::{new(min, share), fixed(w), fr(s), auto(), min_content(), max_content(), fit_content(max), minmax(min, max)}`.

```rust
// grid-cols-[5.5rem_minmax(0,1fr)] gap-x-3 gap-y-1   [run]
el().gaps(4.0, 12.0).grid_columns(&[
    GridTrack::fixed(88.0),
    GridTrack::minmax(GridTrack::fixed(0.0), GridTrack::fr(1.0)),
])
```

`fr(1)` alone is `minmax(auto, 1fr)`, as in CSS: a long truncated cell will push the grid wide without the `minmax(0, …)`.

**Absolute**: `absolute(left, top)` `place.rs:388`; `pin(left, top, right, bottom: Option<f32>)` :409; `left_frac/top_frac/right_frac/bottom_frac` :446-473. `inset-0` = `.pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))`.

**Paint order**: later siblings paint on top. `paint_order(i16)` = z-index among siblings (`el/motion.rs:369`); `raise()` = above the whole window (:362). Mount popups, dialogs and toasts through `rune_headless::root(base, overlays)` (`rune-headless/src/lib.rs:681`) rather than with z-indexes.

**Sticky** (`el/sticky.rs`): `sticky_top(inset)` :143, `sticky_bottom` :162, `sticky_left` :178, `sticky_right` :196. Held while the parent is in view, as in CSS. In a virtual list use `virtual_sticky_headers` instead.

**Anchored**: `anchored(key, side, align, gap)` (`el/anchor.rs:107`), `anchored_fit` :136, `anchored_rect([x, y, w, h], side, align, gap)` :152. For flipping and shifting use `rune_headless::FloatingPlacement`.

**Collapsing**: `animated_height_auto(open, anim)` (`el/layout/animated.rs:65`).

## 5. Clip, scroll and edge fades

- Clip: `clip_rounded(radius)` (`el/visuals/paint.rs:550`), `clip_x` :300, `clip_y` :318. A radius alone does not clip children.
- Scroll: `.scroll(ScrollSpec::default())` (`el/scroll.rs:35`), `.scroll_x()`, `.scroll_xy()`, `scroll_margin` :188.
- Fixed masks: `clip_fade_linear(left, top, right, bottom)` in points; `mask_linear(angle, stops)` with `PI/2` = to right, `PI` = to bottom.

### `scroll-fade-y` / `scroll-fade-x`

Kisa (`K/assets/utilities.css:95+`): a linear mask whose **width** grows from 0 to `size` while the first 96px scroll under the edge, eased `ease-in-out`, and shrinks over the last 96px. `size` is `min(12%, 40px)` of the viewport, or 12px (`--scroll-fade-size: 0.75rem`), or a top size of 8px or 0px.

Rune's `ScrollFade` (`el/scroll/fade.rs:5`) has no such mode: `strength(width)` keeps the width and fades strength over 15 points; `feather(max)` makes the width equal to the hidden distance. The exact version **[run]** (48 points scrolled gives a half-width top fade; the mask stays fixed to the viewport and ramps linearly):

```rust
/// CSS ease-in-out over 96 points.
fn reveal(hidden: f32) -> f32 { Easing::EASE_IN_OUT.eval((hidden / 96.0).clamp(0.0, 1.0)) }

.scroll(ScrollSpec::default())
.on_scroll_offset_state(|s: &mut S, at: ScrollPos, tx: &mut Tx| {
    let n = [reveal(at.offset[1]), reveal(at.max[1] - at.offset[1])];
    if n == s.fade { tx.live_only() } else { s.fade = n }   // no view commit mid-list
})
.clip_fade_linear(0.0, size * s.fade[0], 0.0, size * s.fade[1])
```

`ScrollPos { offset, max, viewport, … }` is at `el/layout_watch.rs:58`; use `at.viewport[1]` for the 12%. The cost is a view commit per scrolled frame inside the 96-point bands only. If that shows on the thread list, fall back there to `ScrollFade::strength(size).linear().full_at(96.0)`, which needs no commits and differs only in how the fade arrives.

### Scroll bars

`ScrollBarStyle` in `R/crates/rune-kit-core/src/scroll_bar/style.rs` can be restyled fully (`native(thumb, thumb_hover)` :383, `width`, `track_inset`, `min_thumb`, `hold`, `fade(enter, leave)`, `always_visible`, `thumb_press`, `gutter`). Two looks are needed:

- Native scrollers: 5px, thumb = `border`, radius 5, transparent track (`K/assets/main.css`).
- `K/components/ui/scroll-area.tsx`: 10px strip, 2px padding (6px thumb), thumb `foreground/25`, `/40` on hover and drag, shown while scrolling, in 100 ms, out 200 ms.

`scrollbar-gutter: stable` (`K/routes/index.tsx:363`, `K/routes/thread.$accountId.$threadId.tsx:24`): pad the content's right edge by the bar's 5 points at all times.

## 6. Paint

**Border**: `border(width, c)` `el/visuals/paint.rs:18` draws inside the box, over the fill. One side: `border_sides([top, right, bottom, left], c)` :345 **[run]**. Dashed: `border_dash(dash, gap)` :101 on top of `border`; Chromium's dash for a 1px border is about 3 on, 3 off, so compare by eye.

**Radius**: `radius(r)` :9, `corners([tl, tr, br, bl])` :53. Kisa's scale, from `--radius: 0.825rem` (`K/assets/main.css:37-43`, :68): sm 7.92, md 10.56, lg 13.2, xl 18.48, 2xl 23.76, 3xl 29.04, 4xl 34.32. `rounded-full` = half the height. Do not use `continuous_corners()`.

**Shadow**: `box_shadow(Shadow { x, y, blur, spread, color, inset })` :121, call once per layer; `blur` is the CSS blur radius. Tailwind 4.3.5 values (`tailwindcss/theme.css:406-412`), all black:

|     | layers (y, blur, spread, alpha) |
| --- | ------------------------------- |
| xs  | 1, 2, 0, .05                    |
| sm  | 1, 3, 0, .1 and 1, 2, -1, .1    |
| md  | 4, 6, -1, .1 and 2, 4, -2, .1   |
| lg  | 10, 15, -3, .1 and 4, 6, -4, .1 |
| 2xl | 25, 50, -12, .25                |

`ring-1 ring-foreground/10` is a further layer with 0 offset, 0 blur, spread 1 **[run]**. `outline(width, offset, color)` :244 also works. If a translucent surface shows its shadow through, add `shadow_outside()` :142 (CSS never draws a shadow under its box).

**Gradients**: `linear_gradient(angle, stops)`, `radial_gradient(…)`, `conic_gradient(center, from_angle, stops)` (`paint.rs:181`). `center` is a fraction, angle 0 is 12 o'clock, clockwise.

Progress ring (`K/components/ui/progress.tsx:80-97`, mask 60% to 62%) **[run]**:

```rust
el().size(16.0, 16.0).radius(8.0)
    .conic_gradient([0.5, 0.5], 0.0, [(0.0, c), (v, c), (v, Color::TRANSPARENT), (1.0, Color::TRANSPARENT)])
    .cutout_circle([8.0, 8.0], 4.8, 4.96)
```

Under it goes the same ring in the solid colour at 25% opacity. Indeterminate: `v = 0.25` plus `.looping(LoopSpec::rotation(1.0))`.

AI button (`K/components/ui/button.tsx`): a clipped box holding a square twice its width with a conic gradient primary, secondary, accent, primary and `LoopSpec::rotation(5.0)`, a card-coloured layer inset 1, then the content. `LoopSpec::conic_angle(5.0)` (`rune-motion/src/looping.rs:87`) on one element avoids the oversized square.

**Opacity**: `opacity(o)` :22 composites the subtree as a group, as CSS does.

**Blur**: `backdrop_blur(σ)` (`el/backdrop.rs:261`) takes the CSS `blur()` value. `backdrop-blur-xs` = 4, `-xl` = 24 (`theme.css:476-480`). Rune skips it under the OS "Reduce transparency" setting; keep the fill opaque enough (the selection bar is `popover/90`).

**Blend**: `BlendMode::{Darken, Lighten}` exist (`rune-core/src/blend_mode.rs:41`). `K/components/ui/avatar.tsx` applies them to a pseudo-element with no fill, which draws nothing visible, so drop it.

## 7. Hover, press, focus, cursor

```rust
// Tailwind's default transition: 150ms cubic-bezier(.4,0,.2,1)   (theme.css:492-493)   [run]
const TW: Easing = Easing::cubic(0.4, 0.0, 0.2, 1.0);
fn tw(ms: f32) -> Curve { Curve::tween(ms / 1000.0, TW) }          // rune-motion/src/curve.rs:23
```

Easing names clash. Tailwind `ease-out` is `cubic(0, 0, 0.2, 1)` and `ease-in-out` is `cubic(0.4, 0, 0.2, 1)` (`theme.css:435-436`). Rune's `Easing::EASE_OUT` and `EASE_IN_OUT` are the plain CSS keywords (`rune-motion/src/easing.rs:29-30`). Use the constants only where Kisa writes plain CSS, such as the scroll fade.

- `hover_fill(c)` / `press_fill(c)` **replace** the fill, as `:hover { background }` does (`el/visuals/interaction.rs:41`, :53). `hover(c)` / `press(c)` lay a colour over it (:8, :22): not what Tailwind does.
- `hover_border` :65, `press_border` :77, `press_scale(0.97)` :160 (off under reduced motion; in Kisa it is just instant then).
- Curves: `hover_motion(enter, exit)` (`el/visuals/motion.rs:396`), `press_motion(down, up)` :439. Both kinds must be set. Where Kisa has no `transition-*` class, pass `Anim::INSTANT` twice; do it once with `hover_motion_within` on the root.
- Parent hover changing a child: `.hover_group_pointer()` on the parent (:305; pointer only, like `:hover`), then on the child `group_color(c)` :318, `group_opacity(rest, hovered)` :312, `group_fill(c)` :334, and `group_motion(enter, exit)`. **There is no direct "hover text colour" on the parent**: `hover:text-foreground` (25 uses) always takes this form.
- Kisa's `hover` variant skips disabled elements (`K/assets/utilities.css:11-83`): leave the hover calls off when disabled.
- `.disabled(true)` (`el/a11y/properties.rs:460`) does not dim; add `.opacity(0.5)`.
- Changing a fill from state (selected, checked) is instant under the root recipe. Where Kisa animates it, use `.motion(…)` with a spring, or drive opacity with `opacity_motion(tw(150.0))` (`el/motion.rs:392`): `motion` takes a `Spring`, not a tween. See gap 5.

Button **[run]** (28 high, laid out at 61.03 wide with an icon, 45.03 without):

```rust
let content = row().key(key).h(28.0).pl(if has_icon { 6.0 } else { 8.0 }).pr(8.0).center().gap(4.0)
    .radius(10.56).fill(t.primary)
    .hover_fill(t.primary.alpha(t.primary.a * 0.8)).hover_motion(tw(150.0), tw(150.0))
    .press_scale(0.97).press_motion(tw(150.0), tw(150.0))
    .child(icon(&ARCHIVE, 14.0).color(t.primary_foreground))
    .child(text(label).font(XS_RELAXED_MEDIUM).color(t.primary_foreground));
rune_headless::Button::new(content).on_press(|s: &mut S| …).build()
```

This omits the 1px transparent border. If the web button's padding turns out 1px wider per side, add 1 to `pl` and `pr`.

**Focus** (`el/focus/ring.rs`): `focus_ring(width, offset, color)` :13 shows for the keyboard only (`:focus-visible`). `ring-2` = `(2.0, 0.0, ring)`; `ring-2 ring-inset` = `(2.0, -2.0, ring)`; none = `no_focus_ring()` :155. An input with the ring on its wrapper: `focus_within_ring` :52 or `focus_visible_within_ring` :64. Text fields, menu, listbox, list, tree and grid items draw no ring by default.

**Cursor**: `.cursor(Cursor::…)` (`el/layout/pointer.rs:10`), enum at `rune-el/src/input/cursor.rs:31`: `ResizeColumn` (`col-resize`), `Grab`, `Grabbing`, `Pointer`, `Text`, `Copy`, `NotAllowed`. While a press is held use `cx.press_cursor`.

**Window drag**: `window_drag()` (`el/layout/pointer.rs:44`), `no_window_drag()` :76.

## 8. Tooltips

Use `.help("…")` (`el/help.rs:289`) with one `HelpLook`. Setting a look makes Rune draw the tooltip on macOS instead of AppKit. A press, key or scroll hides it until the pointer leaves (`R/crates/rune-runtime/src/runtime/input/help.rs:2-5`), and a key hides it without being consumed (`input/keys/focused.rs:191`), so Escape still reaches the app as in Kisa.

```rust
HelpLook::system(t.dark).fill(t.foreground).ink(t.background).ring(0.0, Color::TRANSPARENT)
    .radius(10.56).padding(12.0, 6.0).font(XS).max_width(Some(320.0)).gap(4.0)
    .delay(0.0).fade(0.1, 0.1, 0.95).shadows([]).side(Side::Top)          // [run]
```

It flips below when there is no room above. Per element: `help_side`, `help_delay`, `help_when_truncated` (:310), `help_open` (:426). Shortcut keys inside the tooltip: `HelpLook::keycaps(fill, ink, font, upper)` and `keycap_shape(height, pad_x, radius, gap, lead)`; Kisa's keycap fill is `background/20` in light, `/10` in dark.

Three differences: (1) closing on press fades 0.1 s where Kisa closes at once; (2) `arrow(h)` is a sharp triangle where Kisa has a 10px square turned 45 degrees with radius 2; (3) `fade` uses ease-out in and ease-in out. For tooltips with rich content, or if (2) matters, mount an own popup: `anchored(key, Side::Top, Align::Center, 4.0)`, the arrow as `el().size(10,10).radius(2.0).rotate(FRAC_PI_4)`, and state from `rune_headless::TooltipState`.

## 9. Colour and theme

`R/crates/rune-core/src/color.rs`: `oklch(l, c, h)` :14, `oklcha(l, c, h, a)` :18, `hex(&str) -> Option<Color>` :526, `Color::srgb(0xRRGGBB)` :309, `Color::srgba(0xRRGGBBAA)` :316, `.alpha(a)` :338, `.mix` :343 (linear), `.to_oklab()` :366 / `Color::from_oklab` :400. Hue is in degrees. `color-mix(in oklch, …)`: mix in Oklab by hand; the two uses mix near-greys, so the difference from OKLCH is negligible.

| token | light | dark |
| --- | --- | --- |
| background, sidebar | `oklch(.977,.002,260)` | `#101011` |
| foreground | `oklch(.145,0,0)` | `#e7e7e9` |
| card, popover | `oklch(1,0,0)` | `oklch(.205,0,0)` |
| card-, popover-foreground | `oklch(.145,0,0)` | `oklch(.985,0,0)` |
| primary | `oklch(.205,0,0)` | `oklch(.922,0,0)` |
| primary-foreground | `oklch(.985,0,0)` | `oklch(.205,0,0)` |
| secondary | `oklch(.928,.003,260)` | `oklch(.22645,0,0)` |
| muted, accent | `oklch(.928,.003,260)` | `oklch(.269,0,0)` |
| secondary-, accent-foreground | `oklch(.205,0,0)` | `oklch(.985,0,0)` |
| muted-foreground, ring | `oklch(.49,0,0)` | `#a0a0a5` |
| unread | `#3168b7` | `#90b8ee` |
| mail-star | `#b26a00` | `#fac05c` |
| destructive | `oklch(.577,.245,27.325)` | `oklch(.704,.191,22.216)` |
| border | `oklch(.922,0,0)` | white, alpha .05 |
| input | `oklch(.82,.006,260)` | white, alpha .15 |
| sidebar-foreground | `#3c3c40` | `#c1c1c4` |
| sidebar-primary | `oklch(.205,0,0)` | `oklch(.488,.243,264.376)` |
| sidebar-accent | `oklch(.936,.004,260)` | `#242426` |
| sidebar-accent-foreground | `oklch(.205,0,0)` | `oklch(.985,0,0)` |
| sidebar-border | `oklch(.922,0,0)` | white, alpha .08 |

Source: `K/assets/main.css:68-141`. `destructive-foreground` = background; `sidebar-primary-foreground` = `oklch(.985,0,0)` in both.

**Switching.** Kisa stores `dark | light | system`, default **dark**, unknown values read as dark, shared by all windows (`K/components/shell/theme-provider.tsx`). Resolve in the view and set the native chrome in the handler, as `R/examples/settings/src/panes.rs:12-16` and `src/main.rs` (`apply_color_scheme`) do:

```rust
let dark = match pref { ColorScheme::System => cx.system_dark(), ColorScheme::Light => false, ColorScheme::Dark => true };
// in the handler:
tx.set_color_scheme(scheme);       // this window      el/tx/window.rs:174
handle.set_color_scheme(scheme);   // AppHandle: every window
```

The example then calls `tx.color_motion(motion::CALM)`; leave that out, as Kisa switches at once.

## 10. Fonts and text metrics

**Files**: `@fontsource-variable/geist` and `geist-mono` 5.3.1 (OFL, `LICENSE` in each package). woff2 subsets only. Copy every `*-wght-normal.woff2`: Geist has latin, latin-ext, cyrillic, cyrillic-ext, vietnamese; Geist Mono also symbols2. Kisa loads no italics, so italics are synthetic in both apps.

- The family names inside the files are **`Geist`** and **`Geist Mono`**, not "Geist Variable". **[run]**
- The `wght` axis works: 100, 400, 500, 600 and 900 all render distinct. Latin and Cyrillic from separate subset files combine under one family. Synthetic italic works. **[run]**
- `'tnum' 1` works on Geist; Geist Mono needs nothing. **[run]**
- To add a face later: `tx.add_static_font(bytes)` (`el/tx/appearance.rs:194`).

**`TextStyle`** (`R/crates/rune-core/src/tok.rs`): `TextStyle::new(size, weight).lh(px).tracking(points).mono().family(Family::Named("…")).features("'tnum' 1").italic()`. All `const`.

| Tailwind          | size / line |     | multiplier        |               |
| ----------------- | ----------- | --- | ----------------- | ------------- |
| `text-xs`         | 12 / 16     |     | `leading-none`    | 1             |
| `text-xs/relaxed` | 12 / 19.5   |     | `leading-snug`    | 1.375         |
| `text-sm`         | 14 / 20     |     | `leading-normal`  | 1.5           |
| `text-base`       | 16 / 24     |     | `leading-relaxed` | 1.625         |
| `text-lg`         | 18 / 28     |     | `tracking-tight`  | -0.025 x size |
| `text-xl`         | 20 / 28     |     | `tracking-wide`   | 0.025 x size  |
| `text-[13px]/5`   | 13 / 20     |     | `tracking-wider`  | 0.05 x size   |

`text-[13px]` with no line height inherits its parent's line height. When that parent has a unitless one, recompute it: 13px under `leading-relaxed` is 21.125, not 19.5. The same applies to `text-[0.625rem]` (10px; 16.25 under relaxed).

**Line boxes** match CSS: laid-out heights came out as exactly 16, 19.5, 20, 20 and 16.25 for the styles above **[run]**. Half-leading is split evenly, and ascent and descent are rounded as Chromium does (`R/crates/rune-text/src/layout/inline_fit.rs:1-12`). Heights stay fractional (`exact_lines`, the default, `el/text.rs:469`); do not use `rounded_lines`. For reference, "Inbox 128" measures 52.70 at 12/400 and 61.48 at 14/400: compare those with the web app first if widths look off.

**Smoothing**: `antialiased` is only on the main window's root (`K/routes/__root.tsx:38`, `K/components/shell/app-shell.tsx:128`), so main uses `FontSmoothing::Off` and account setup and attachment preview use `On` (`tx.set_font_smoothing`, `el/tx/appearance.rs:65`). The setting is per window, not per element.

## 11. Truncation, spans, selection

- `truncate()` `el/text/wrap.rs:95` (sets shrink and min-width 0 on the text itself; its parents still need `.shrink().min_w(0.0)`). `max_lines(n)` :377 = `line-clamp-n`.
- `text_case(TextCase::Uppercase)` `el/text.rs:479`. `tabular-nums` = `.features("'tnum' 1")` in the style.
- Break long words: `wrap_anywhere()` (`el/text/wrap.rs:191`).
- Selection is off by default, like Kisa's `user-select: none`. `selectable(true)` (`el/text/selection.rs:22`) is needed at the `select-text` sites: `thread-header.tsx:341`, `message-body.tsx:346`, `message-quotes.tsx:123`, `email-composer.tsx:223` (all in `K/components/mail/`). `selection_group` (:69) lets one drag cross several texts.

Rich text **[run]**: offsets are **byte** offsets (`rune-text-types/src/span/mod.rs:46`).

```rust
rich(body, vec![Span::new(0, 5).bold(), Span::new(6, 11).italic(), Span::new(24, 28).mono()]).wrap()
```

`bold()` is weight 600; for `font-medium` use `.weight(500.0)`. `Span` has `size`, `color`, `bg` + `bg_pad`, `underline`; `SpanStyle` (`span/style.rs:156`) adds family, features and baseline. Links: `.link(Link::new(range, id).href(url).hover(LinkPaint::new().color(c)))` (`span/link.rs:34-74`); each is a Tab stop. Chips with their own box (`.template-variable`): `PillStyle` (`rune-el/src/el.rs:269`).

**No `text-wrap: balance`.** Only `rune::text::set_pretty_wrap(true)`, which is global (`rune-text-types/src/spec.rs:808`). See gap 4.

## 12. Icons and images

**Lucide.** Rune ships none. Kisa uses about 95 from `lucide-react` 1.91.0 (ISC; keep its licence text). Write a one-off script that reads `__iconData.node` from `node_modules/lucide-react/dist/esm/icons/<name>.mjs` and prints statics; only the installed package is needed. **[run]**

```rust
macro_rules! lucide { ($n:literal, $b:literal) => { Icon { name: $n, view: 24.0, body: concat!(
    r#"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"#, $b, "</g>") } } }
static ARCHIVE: Icon = lucide!("archive", r#"<rect width="20" height="5" x="2" y="3" rx="1"/><path d="M4 8v11a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8"/><path d="M10 12h4"/>"#);
icon(&ARCHIVE, 16.0).color(t.muted_foreground)
```

- `icon` is `el.rs:507`; `Icon` is `rune-text-types/src/icon/mod.rs:26`. Colour follows `.color`, `group_color`, or the window's foreground.
- `stroke-[1.65]` = `.icon_stroke_scale(0.825)`, `stroke-[1.8]` = `0.9`, `strokeWidth={3}` = `1.5` (`el/visuals/paint.rs`, `icon_stroke_scale`).
- `fill-current` (starred): a second static with `fill="currentColor"` in the group.
- `animate-spin`: `.looping(LoopSpec::rotation(1.0))` (`rune-motion/src/looping.rs:78`). Under reduced motion loops are held unless `.essential(true)`.
- `animate-pulse` (2 s, `cubic-bezier(.4,0,.6,1)`, opacity 1 to 0.5): `LoopSpec::opacity(2.0, 0.0, 0.5, 1.0).easing(…)` (:64); phase not checked.

**Provider logos** (`K/assets/providers/`) through `Icon::svg(name, include_str!(…))` **[run]**:

- `gmail.svg` renders in full colour as is.
- `outlook.svg` renders as a **one-colour silhouette** as is, because its colours sit in `style="fill:url(#a)…"`. Turning each `style` declaration into an attribute (`fill="url(#a)"`, `stop-color="…"`) makes it render correctly. Commit the converted copy: `perl -pe 's/style="([^"]*)"/join " ", map { my($k,$v)=split \/:\/,$_,2; "$k=\"$v\"" } grep {length} split \/;\/,$1/ge'`
- `apple.svg` names no colour. Add `fill="currentColor"` to its path and colour it black in light, white in dark; that replaces `dark:invert`.

**Raster images**: `ImageCache::new(waker)` (`R/crates/rune-image/src/cache.rs:288`), `.load(bytes) -> Image` (`cache/load.rs:77`, decoded on a worker), `.svg(bytes, size_pt, scale)` (:389), `load_with_limits` (:109) for anything from a message. Draw with `.pixels_fit(image.pixels(), SurfaceFit::Fill)` for `object-cover`, `SurfaceFit::Fit` for `object-contain` (`el/visuals/image.rs:27`, enum in `rune-image/src/place.rs:16`). The element's radius rounds the image. PNG, JPEG, GIF and WebP are on by default; AVIF needs feature `avif`.

## 13. Kit or primitives

`rune-kit` components take tokens (`Kit`, `Metrics` in `R/crates/rune-kit-core/src/tokens/`), but their motion is fixed: popups scale from 0.96 on springs (in `R/crates/rune-kit-core/src/overlays/`: `overlay.rs:44`, `popup_list.rs:350`, `popover_widget.rs:641`, `hover_card.rs:313`), the switch knob stretches on hover, and button hover is an overlay rather than a replacement. They cannot match exactly.

**Use from the kit, restyled**

| Component | For |
| --- | --- |
| `ScrollBar` + `ScrollBarStyle` | every scroller |
| `RollingText` (`containers/rolling_text.rs:60`) | the toast countdown's NumberFlow; compare digit timing |
| `SplitPane` (`shell/split_pane.rs:180`) | resizable panes; headless `split_drag` if the divider differs |

**Build on `rune-headless`** (constructors in `R/docs/kit-api-index.md:15-4279`)

| Kisa (`K/components/ui/`) | Headless base | Look |
| --- | --- | --- |
| button, toggle | `Button`, `Toggle` | h28 px8 gap4 r-md 12/19.5 medium, icon 14. xs h20 r-sm 10px icon 10; sm h24 icon 12; lg h32 px10 icon 16. Press 0.97, not when it opens a popup; disabled opacity .5 |
| switch | `Switch` | 28x18, thumb 14, travel 12, shadow-xs; hit area 12x8 larger |
| checkbox, radio | `Checkbox`, `RadioGroup` | 16; r4 with check 14, no mark transition; dot 8 |
| tabs | `Tabs` | h32 px8 gap10 13px r-md; selected `muted`, or `sidebar-accent` when vertical |
| menu | `Menu`, `MenuAimTracker` | r-lg p4 min-w 128 shadow-md ring-1; items min-h28 px8 py4 gap8 r-md; highlight `foreground/10`; gap 4; **no open or close animation** |
| select | `Select` | trigger h28 pl8 pr6; list opens **over** the trigger with the chosen row on it; .95 + fade 100 ms |
| popover | `Popover` | w288 p10 gap16 r-lg shadow-md ring-1, gap 4, 100 ms |
| dialog, alert dialog | `Dialog`, `AlertDialog` | backdrop black/80 + blur 4; panel max-w 384, width at most window - 32, p16 gap16 (alert 12) r-xl ring-1; .95 + fade 100 ms |
| toast | `Toast`, `ToastRegion` | right 24, bottom 24, w356 p16 r-lg shadow-lg; peek 14, scale 1 - .05 i, 400 ms ease-out |
| command, combobox | `Combobox`, `Listbox` | max-h 288, search h32, no scroll bar |
| accordion, collapsible | `Disclosure` + `animated_height_auto` |  |
| date, time, colour pickers | `DatePicker`, `TimeField`, `ColorPicker` | day cell 24, r-md |
| sortable rows, shortcut recorder | `sortable`, `ShortcutRecorder` |  |

**Plain primitives, no behaviour**: badge (h20 px8 10px medium, full radius; count h16 min-w16), kbd (h20 min-w20 px4 r-lg 10px medium on `muted`), separator, avatar (32/40/24), breadcrumb, empty, field, item, alert, input group surface, progress (track 4, bar 300 ms ease-out), spinner (Loader2 16). The kit's own spinners look different.

Popup shell, for select, popover, dialog and tooltip **[run]** (enter and exit both take 100 ms):

```rust
.animated_changes()                                   // required under the root recipe
.origin(0.0, 0.0)                                     // the side facing the trigger
.transition(Transition::scale_anchor(0.95, Vec2::new(0.0, 0.0)))   // rune-motion/src/transition.rs:264
.transition_motion(tw(100.0), tw(100.0))              // el/motion.rs:482
```

## 14. Tailwind to Rune

Spacing: n x 4 points. Counts are uses in `K/`. The Rune calls below compile against this revision; their look was checked only where another section says **[run]**.

| Tailwind | Rune |
| --- | --- |
| `flex` (291) / `flex-col` (108) | `row()` / `col()` |
| `flex-1` (74) | `.grow(1.0)` |
| `min-w-0` (139), `min-h-0` (35) | `.min_w(0.0)`, `.min_h(0.0)` |
| `shrink-0` (126) | nothing (default) |
| `items-center` (183) | `.items_center()` |
| `justify-between`, `ml-auto` | `.justify_between()`, `spacer()` |
| `gap-2` (89), `gap-1.5` (51), `gap-x-3 gap-y-1` | `.gap(8.0)`, `.gap(6.0)`, `.gaps(4.0, 12.0)` |
| `grid place-items-center` | `.center()` |
| `w-full` (63), `max-w-full` | `.w_full()`, `.max_w_full()` |
| `max-w-[55%]` | `.max_w_frac(0.55)` |
| `max-w-xs / sm / md / lg / xl / 2xl / 3xl / 6xl` | 320 / 384 / 448 / 512 / 576 / 672 / 768 / 1152 |
| `w-[clamp(10.5rem,31%,16rem)]` | `(0.31 * parent_w).clamp(168.0, 256.0)` |
| `max-h-[calc(100svh-Xrem)]` | `.max_h(cx.window_size().1 - 16.0 * X)` |
| `sm:` / `md:` / `max-lg:` | window width `>= 640` / `>= 768` / `< 1024` |
| `size-4` (49), `size-3.5` (28) | `icon(&X, 16.0)`, `icon(&X, 14.0)` |
| `aspect-square` | `.aspect_ratio(1.0)` |
| `absolute inset-0` | `.pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))` |
| `sticky top-0` | `.sticky_top(0.0)` |
| `-space-x-2` | `.ml(-8.0)` on every child but the first |
| `divide-y` | `.border_sides([1.0, 0.0, 0.0, 0.0], border)` on every child but the first |
| `overflow-hidden` (31) | `.clip_rounded(r)` |
| `overflow-y-auto` (22) | `.scroll(ScrollSpec::default())` + scroll bar |
| `no-scrollbar` | scroll without a bar |
| `scroll-fade-y` (11) / `-x` (3) | section 5 |
| `border-b` (10), `border-t` (7) | `.border_sides(…).border_layout()` |
| `border-dashed` | `.border(1.0, c).border_dash(3.0, 3.0)` |
| `rounded-md` / `-lg` / `-xl` / `-sm` / `-full` | 10.56 / 13.2 / 18.48 / 7.92 / height / 2 |
| `bg-muted/40` | `.fill(pct(t.muted, 0.4))` |
| `dark:bg-input/30` (11) | `if t.dark { pct(t.input, 0.3) } else { pct(t.input, 0.2) }` |
| `ring-1 ring-foreground/10` | shadow layer with spread 1 |
| `shadow-md` | two `.box_shadow` layers |
| `hover:bg-muted` | `.hover_fill(t.muted)` + `.hover_motion` |
| `hover:text-foreground` (25) | `.hover_group_pointer()` + child `.group_color` |
| `group-hover:opacity-100 opacity-0` | child `.group_opacity(0.0, 1.0)` |
| `active:scale-[0.97]` | `.press_scale(0.97)` |
| `focus-visible:ring-2` (19), `ring-inset` (8) | `.focus_ring(2.0, 0.0 or -2.0, t.ring)` |
| `transition-colors` (20) | `.hover_motion(tw(150.0), tw(150.0))` |
| `starting:/ending:opacity-0 scale-95 duration-100` | popup shell, section 13 |
| `animate-spin` (23) | `.looping(LoopSpec::rotation(1.0))` |
| `text-muted-foreground` (166) | `.color(t.muted_foreground)` |
| `font-medium` / `font-semibold` | weight 500 / 600 |
| `truncate` (72), `line-clamp-2` | `.truncate()`, `.wrap().max_lines(2)` |
| `tabular-nums` (16) | `.features("'tnum' 1")` |
| `uppercase` | `.text_case(TextCase::Uppercase)` |
| `select-text` (4) / `select-none` | `.selectable(true)` / nothing |
| `sr-only` (13) | `.label("…")` on the control, no element |
| `hidden` | leave the element out; `.hidden(true)` if its state must survive |
| `pointer-events-none` | nothing for plain boxes, which take no input; `.inert()` for a subtree with controls |
| `backdrop-blur-xs` / `-xl` | `.backdrop_blur(4.0)` / `(24.0)` |
| `cursor-col-resize` | `.cursor(Cursor::ResizeColumn)` |
| `[-webkit-app-region:drag]` | `.window_drag()` |

`fn pct(c: Color, k: f32) -> Color { c.alpha(c.a * k) }`

## 15. Gaps

1. **Default motion.** Forgetting the root recipe makes the app feel wrong everywhere; forgetting `.animated_changes()` drops a popup's animation. Put both in shared helpers (`window_root`, `popup_shell`) and test with `rt.presented(key)`, which returns `([x, y, w, h], opacity)`.
2. **Scroll fade** needs the hand-written version in section 5. Measure its view commits on the thread list.
3. **Outlook logo** needs the converted SVG.
4. **No balanced wrapping.** Five sites: `alert-dialog.tsx:89`, `alert.tsx:70`, `empty.tsx:19` and `:108`, `field.tsx:157`. The first two switch to `pretty` from 768px wide. Proposal: a helper that finds the narrowest width keeping the same line count and sets `max_w`; until then set fixed widths, since most of these strings are static.
5. **State-driven colour changes with a CSS curve.** `motion` takes only a `Spring`. For a switch or a selected row with `transition-colors`, use a short spring without bounce (`Spring::new(0.15, 0.0)`) or cross-fade two layers with `opacity_motion(tw(150.0))`. Not tested.
6. **Colour interpolation** runs in Oklab, CSS in sRGB. Endpoints are equal; between near-greys over 150 ms the difference should not be visible.
7. **Select over its trigger**: compute the list's position from the chosen row and place it with `anchored_rect`.
8. **Tooltip** differences in section 8.
9. **Border space**: decide per component whether the web's 1px transparent border widens the box, and check against screenshots.
10. **Not verified**: dashed border rhythm, backdrop blur strength, pulse phase, `RollingText` against NumberFlow, native (non-headless) window rendering, and any pixel comparison with the Electron app.
