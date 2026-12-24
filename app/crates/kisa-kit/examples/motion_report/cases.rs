//! Each helper against the curve it should follow.

use super::stage::{Cause, DIALOG, FPS, OFF, ON, PANEL, Play, ROW, SIDEBAR, Stage};
use kisa_kit::Motion;
use kisa_kit::motion::{TW, secs};
use kisa_kit::scroll_fade::FadeSize;
use rune::Easing;
use std::f32::consts::FRAC_PI_2;

/// The most a measured frame may be off: half a pixel at 2x, or half of one of
/// 255 opacity steps.
const POINTS: f32 = 0.25;
const SHARE: f32 = 0.002;

pub struct Report {
    pub failed: usize,
}

impl Report {
    pub fn line(&mut self, name: &str, error: f32, allowed: f32, unit: &str) {
        let ok = error <= allowed;
        self.failed += usize::from(!ok);
        println!(
            "{} {name:<62} {error:>8.4} {unit}",
            if ok { "ok  " } else { "OFF " }
        );
    }

    fn check(&mut self, name: &str, holds: bool) {
        self.failed += usize::from(!holds);
        println!("{} {name}", if holds { "ok  " } else { "OFF " });
    }

    /// `measured` frame by frame against `expected(seconds)`.
    fn curve(
        &mut self,
        name: &str,
        measured: &[f32],
        allowed: f32,
        unit: &str,
        expected: impl Fn(f32) -> f32,
    ) {
        let error = (1_u16..)
            .zip(measured)
            .map(|(frame, value)| (value - expected(seconds(frame))).abs())
            .fold(0.0, f32::max);
        self.line(name, error, allowed, unit);
    }
}

fn seconds(frame: u16) -> f32 {
    f32::from(frame) / FPS as f32
}

/// How far along a tween is.
fn progress(easing: Easing, duration: f32, at: f32) -> f32 {
    easing.eval((at / duration).clamp(0.0, 1.0))
}

fn ease(duration: f32) -> impl Fn(f32) -> f32 {
    move |at| progress(Easing::EASE_IN_OUT, duration, at)
}

fn tailwind(duration: f32) -> impl Fn(f32) -> f32 {
    move |at| progress(TW, duration, at)
}

/// Frame by frame, `value` of `key` or `gone` once it is not drawn.
fn track(play: &mut Play, key: &str, count: usize, value: usize, gone: f32) -> Vec<f32> {
    play.record(key, count)
        .into_iter()
        .map(|sample| sample.map_or(gone, |sample| sample[value]))
        .collect()
}

const X: usize = 0;
const Y: usize = 1;
const W: usize = 2;
const OPACITY: usize = 4;

pub fn run() -> usize {
    let mut report = Report { failed: 0 };
    for cause in [Cause::Input, Cause::Animated] {
        println!("\n{cause:?}");
        sidebar(&mut report, cause);
        panel(&mut report, cause);
        popup(&mut report, cause);
        rows(&mut report, cause);
    }
    println!("\nA change with no input that forgets tx.animated()");
    bare(&mut report);
    println!("\nInterrupted half way");
    reversals(&mut report);
    println!("\nControls");
    controls(&mut report);
    println!("\nEntrances and loops");
    entrances(&mut report);
    println!("\nScroll fades");
    scroll_fades(&mut report);
    println!("\nLists");
    lists(&mut report);
    println!("\nModes");
    modes(&mut report);
    report.failed
}

fn sidebar(report: &mut Report, cause: Cause) {
    let mut play = Play::new(|_| ());
    play.change(cause, |s| s.sidebar = false);
    let main = track(&mut play, "main", 30, X, f32::NAN);
    let curve = ease(secs::SIDEBAR);
    report.curve("sidebar closes, 200 ms ease", &main, POINTS, "pt", |t| {
        SIDEBAR * (1.0 - curve(t))
    });

    play.change(cause, |s| s.sidebar = true);
    let mut apart = 0.0_f32;
    let mut content_width = 0.0_f32;
    let aside: Vec<f32> = (0..30)
        .map(|_| {
            play.frames(1);
            let aside = play.sample("aside").unwrap_or_default();
            let content = play.sample("sidebar-panel").unwrap_or_default();
            // The content's trailing edge rides the sidebar's.
            apart = apart.max((content[X] + content[W] - aside[W]).abs());
            content_width = content_width.max((content[W] - SIDEBAR).abs());
            aside[W]
        })
        .collect();
    report.curve("sidebar opens", &aside, POINTS, "pt", |t| {
        SIDEBAR * curve(t)
    });
    report.line(
        "  its content stays on the trailing edge",
        apart,
        POINTS,
        "pt",
    );
    report.line("  and keeps its width", content_width, 0.0, "pt");
}

fn panel(report: &mut Report, cause: Cause) {
    let mut play = Play::new(|_| ());
    let top = play.sample("below").unwrap_or_default()[Y];
    play.change(cause, |s| s.panel = true);
    let mut instant = 0.0;
    let below: Vec<f32> = (0..24)
        .map(|frame| {
            play.frames(1);
            if frame == 0 {
                instant = play.sample("plain").unwrap_or_default()[W];
            }
            play.sample("below").unwrap_or_default()[Y] - top
        })
        .collect();
    let curve = tailwind(secs::DEFAULT);
    report.curve(
        "panel opens to its content's height, 150 ms",
        &below,
        POINTS,
        "pt",
        |t| PANEL * curve(t),
    );
    report.check(
        "  a plain width beside it lands in the same frame",
        instant == 90.0,
    );
}

fn popup(report: &mut Report, cause: Cause) {
    let mut play = Play::new(|_| ());
    play.change(cause, |s| s.popup = true);
    let mut newcomer = 0.0;
    let mut scale = Vec::new();
    let mut opacity = Vec::new();
    for frame in 0..16 {
        play.frames(1);
        if frame == 0 {
            newcomer = play.sample("newcomer").unwrap_or_default()[OPACITY];
        }
        let sample = play.sample("popup-panel").unwrap_or_default();
        scale.push(sample[W] / 200.0);
        opacity.push(sample[OPACITY]);
    }
    let curve = tailwind(secs::POPUP);
    report.curve("popup grows .95 to 1, 100 ms", &scale, SHARE, "x", |t| {
        0.95 + 0.05 * curve(t)
    });
    report.curve("  and fades in", &opacity, SHARE, "", &curve);
    report.check(
        "  a plain newcomer is whole in its first frame",
        newcomer == 1.0,
    );

    play.change(cause, |s| s.popup = false);
    let out = track(&mut play, "popup-panel", 16, OPACITY, 0.0);
    // Rune unmounts a leaving element once it is below 1/255.
    report.curve("popup fades out", &out, 0.005, "", |t| 1.0 - curve(t));
}

fn rows(report: &mut Report, cause: Cause) {
    let mut play = Play::new(|_| ());
    let place = |play: &Play, key: &str| play.sample(key).map(|s| s[Y]);
    let from = place(&play, "row-2").unwrap_or_default();
    let removed = place(&play, "row-1").unwrap_or_default();

    play.change(cause, |s| {
        s.rows.remove(1);
    });
    let mut follower = Vec::new();
    let mut leaving = Vec::new();
    let mut strayed = 0.0_f32;
    for _ in 0..36 {
        play.frames(1);
        follower.push(from - place(&play, "row-2").unwrap_or_default());
        let gone = play.sample("row-1");
        leaving.push(gone.map_or(0.0, |s| s[OPACITY]));
        strayed = strayed.max(gone.map_or(0.0, |s| (s[Y] - removed).abs()));
    }
    let glide = ease(secs::ROW_GLIDE);
    let fade = ease(secs::ROW_FADE);
    report.curve(
        "row below glides up, 240 ms",
        &follower,
        POINTS,
        "pt",
        |t| ROW * glide(t),
    );
    report.curve(
        "  removed row fades out, 160 ms",
        &leaving,
        0.005,
        "",
        |t| 1.0 - fade(t),
    );
    report.line("  in its old place", strayed, 0.0, "pt");

    play.change(cause, |s| s.rows.insert(1, 1));
    let back = track(&mut play, "row-1", 30, OPACITY, 0.0);
    report.curve("  put back, it fades in", &back, SHARE, "", &fade);
}

fn bare(report: &mut Report) {
    let mut play = Play::new(|_| ());
    let from = play.sample("row-2").unwrap_or_default()[Y];
    play.change(Cause::Bare, |s| {
        s.rows.remove(1);
    });
    play.frames(1);
    let moved = from - play.sample("row-2").unwrap_or_default()[Y];
    report.check("rows jump", (moved - ROW).abs() < 0.01);
    report.check(
        "  and the removed one is cut",
        play.sample("row-1").is_none(),
    );
    play.change(Cause::Bare, |s| s.popup = true);
    play.frames(1);
    let popup = play.sample("popup-panel").unwrap_or_default();
    report.check("popups appear whole", popup[OPACITY] == 1.0);

    play.change(Cause::Bare, |s| s.sidebar = false);
    play.frames(6);
    let width = play.sample("aside").unwrap_or_default()[W];
    report.check(
        "sizes still travel: collapsible_* do not need it",
        width > 0.0 && width < SIDEBAR,
    );
}

fn reversals(report: &mut Report) {
    // A CSS transition: at once, and only as long as it had travelled.
    let mut play = Play::new(|_| ());
    play.change(Cause::Input, |s| s.popup = true);
    play.frames(4);
    let reached = tailwind(secs::POPUP)(seconds(4));
    play.change(Cause::Input, |s| s.popup = false);
    let out = track(&mut play, "popup-panel", 14, OPACITY, 0.0);
    report.curve("popup closed while opening (CSS)", &out, 0.005, "", |t| {
        reached * (1.0 - progress(TW, secs::POPUP * reached, t))
    });

    let mut play = Play::new(|_| ());
    let top = play.sample("below").unwrap_or_default()[Y];
    play.change(Cause::Input, |s| s.panel = true);
    play.frames(8);
    let reached = tailwind(secs::DEFAULT)(seconds(8));
    play.change(Cause::Input, |s| s.panel = false);
    let below: Vec<f32> = track(&mut play, "below", 20, Y, f32::NAN)
        .into_iter()
        .map(|y| y - top)
        .collect();
    report.curve(
        "panel closed while opening (CSS)",
        &below,
        POINTS,
        "pt",
        |t| PANEL * reached * (1.0 - progress(TW, secs::DEFAULT * reached, t)),
    );

    // A motion/react tween: from where it is, over its full time.
    let mut play = Play::new(|_| ());
    play.change(Cause::Input, |s| s.sidebar = false);
    play.frames(10);
    let reached = 1.0 - ease(secs::SIDEBAR)(seconds(10));
    play.change(Cause::Input, |s| s.sidebar = true);
    let aside = track(&mut play, "aside", 30, W, f32::NAN);
    let curve = ease(secs::SIDEBAR);
    report.curve(
        "sidebar opened while closing (tween)",
        &aside,
        POINTS,
        "pt",
        |t| SIDEBAR * (reached + (1.0 - reached) * curve(t)),
    );

    let mut play = Play::new(|_| ());
    let from = play.sample("row-3").unwrap_or_default()[Y];
    play.change(Cause::Animated, |s| {
        s.rows.remove(1);
    });
    play.frames(12);
    let curve = ease(secs::ROW_GLIDE);
    let reached = ROW * curve(seconds(12));
    play.change(Cause::Animated, |s| {
        s.rows.remove(1);
    });
    let gone: Vec<f32> = track(&mut play, "row-3", 36, Y, f32::NAN)
        .into_iter()
        .map(|y| from - y)
        .collect();
    report.curve(
        "row sent further while gliding (tween)",
        &gone,
        POINTS,
        "pt",
        |t| reached + (2.0 * ROW - reached) * curve(t),
    );

    let mut play = Play::new(|_| ());
    play.change(Cause::Animated, |s| {
        s.rows.remove(1);
    });
    play.frames(10);
    let reached = 1.0 - ease(secs::ROW_FADE)(seconds(10));
    play.change(Cause::Animated, |s| s.rows.insert(1, 1));
    let back = track(&mut play, "row-1", 24, OPACITY, 0.0);
    let curve = ease(secs::ROW_FADE);
    report.curve(
        "row put back while leaving (tween)",
        &back,
        0.005,
        "",
        |t| reached + (1.0 - reached) * curve(t),
    );
}

fn controls(report: &mut Report) {
    let curve = tailwind(secs::DEFAULT);

    let mut play = Play::new(|_| ());
    let (x, y) = play.rt.find("press").unwrap_or_default();
    play.rt.pointer_move(x, y);
    play.rt.pointer_down(x, y);
    let down: Vec<f32> = track(&mut play, "press", 20, W, f32::NAN);
    report.curve("button pressed to .97", &down, 0.05, "pt", |t| {
        40.0 * (1.0 - 0.03 * curve(t))
    });
    play.rt.pointer_up(x, y);
    let up = track(&mut play, "press", 20, W, f32::NAN);
    report.curve("  and released", &up, 0.05, "pt", |t| {
        40.0 * (0.97 + 0.03 * curve(t))
    });

    let mut hover = |key: &str| -> Vec<f32> {
        let (x, y) = play.rt.find(key).unwrap_or_default();
        play.rt.pointer_move(x, y);
        (0..20)
            .map(|_| {
                play.frames(1);
                play.element(key).map_or(f32::NAN, |e| e.hover)
            })
            .collect()
    };
    let eased = hover("hover");
    report.curve("hover fill with hover_motion", &eased, SHARE, "", &curve);
    let instant = hover("hover-instant");
    report.curve(
        "hover fill without it is instant",
        &instant,
        0.0,
        "",
        |_| 1.0,
    );

    let mut play = Play::new(|_| ());
    play.change(Cause::Input, |s| {
        s.moved = true;
        s.tracks.fill.set(ON);
    });
    let mut state = Vec::new();
    let mut live = Vec::new();
    let mut shown = Vec::new();
    let mut slides = Vec::new();
    let mut slides_bare = Vec::new();
    let mut scales = Vec::new();
    let mut turns = Vec::new();
    let start = play.sample("slides").unwrap_or_default()[X];
    let start_bare = play.sample("slides-bare").unwrap_or_default()[X];
    for _ in 0..20 {
        play.frames(1);
        let lightness = |key: &str| play.element(key).map_or(f32::NAN, |e| e.fill.to_oklab()[0]);
        state.push(lightness("fill-state"));
        live.push(lightness("fill-live"));
        shown.push(play.sample("shown").unwrap_or_default()[OPACITY]);
        slides.push(play.sample("slides").unwrap_or_default()[X] - start);
        slides_bare.push(play.sample("slides-bare").unwrap_or_default()[X] - start_bare);
        scales.push(play.element("scales").map_or(f32::NAN, |e| e.scale));
        turns.push(play.sample("turns").unwrap_or_default()[W]);
    }
    report.curve("shown(): opacity from state", &shown, SHARE, "", &curve);
    report.curve(
        "offset from state in an island",
        &slides,
        POINTS,
        "pt",
        |t| 12.0 * curve(t),
    );
    report.curve("  outside one it jumps", &slides_bare, 0.0, "pt", |_| 12.0);
    report.curve("scale from state", &scales, SHARE, "x", |t| {
        1.0 - 0.5 * curve(t)
    });
    report.curve("turn from state", &turns, POINTS, "pt", |t| {
        let turn = FRAC_PI_2 * curve(t);
        100.0 * turn.cos() + 10.0 * turn.sin()
    });
    report.curve("fill from state is instant", &state, 0.001, "", |_| 1.0);
    let from = OFF.to_oklab()[0];
    report.curve("live_fill(smooth_with): lightness", &live, 0.01, "", |t| {
        from + (1.0 - from) * curve(t)
    });
}

fn entrances(report: &mut Report) {
    let mut play = Play::new(|_| ());
    play.change(Cause::Input, |s| s.moved = true);
    let frames: Vec<[f32; 5]> = play
        .record("entrance", 20)
        .into_iter()
        .map(Option::unwrap_or_default)
        .collect();
    let rest = frames.last().copied().unwrap_or_default()[Y];
    let offset: Vec<f32> = frames.iter().map(|f| f[Y] - rest).collect();
    let opacity: Vec<f32> = frames.iter().map(|f| f[OPACITY]).collect();
    let curve = ease(secs::DEFAULT);
    report.curve("entrance() slides 8", &offset, POINTS, "pt", |t| {
        8.0 * (1.0 - curve(t))
    });
    report.curve("  and fades in", &opacity, SHARE, "", &curve);
    play.change(Cause::Input, |s| s.moved = false);
    play.frames(1);
    report.check("  and leaves at once", play.sample("entrance").is_none());

    let mut play = Play::new(|_| ());
    let mut lowest = 1.0_f32;
    let mut highest = 0.0_f32;
    for _ in 0..240 {
        play.frames(1);
        let opacity = play.sample("pulse").unwrap_or_default()[OPACITY];
        lowest = lowest.min(opacity);
        highest = highest.max(opacity);
    }
    report.line("pulse falls to .5", (lowest - 0.5).abs(), 0.005, "");
    report.line("  and comes back to 1", 1.0 - highest, 0.005, "");
}

fn scroll_fades(report: &mut Report) {
    let mut play = Play::new(|_| ());
    let (x, y) = play.rt.find("scroller").unwrap_or_default();
    play.rt.pointer_move(x, y);
    let mut widths = vec![play.rt.state.fades.widths([FadeSize::Auto; 2])];
    for _ in 0..2 {
        play.rt.wheel(x, y, -48.0);
        play.frames(120);
        widths.push(play.rt.state.fades.widths([FadeSize::Auto; 2]));
    }
    // The viewport is taller than 334, so a whole fade is 40.
    for ((name, expected), got) in [
        (
            "scroll fade at the top: none above, whole below",
            [0.0, 40.0],
        ),
        ("  after 48 of 96 points, half", [20.0, 40.0]),
        ("  after 96, whole", [40.0, 40.0]),
    ]
    .into_iter()
    .zip(widths)
    {
        let error = (got[0] - expected[0])
            .abs()
            .max((got[1] - expected[1]).abs());
        report.line(name, error, POINTS, "pt");
    }
}

fn lists(report: &mut Report) {
    let mut play = Play::new(|_| ());
    play.change(Cause::Input, |s| {
        s.list += 1;
        s.rows = (1..30).collect();
    });
    play.frames(1);
    let first = play.sample("row-1").unwrap_or_default();
    report.check("another list under another key is whole at once", {
        first[OPACITY] == 1.0 && play.sample("row-0").is_none()
    });
    let rest = play.sample("row-1").unwrap_or_default()[Y];
    play.frames(30);
    let later = play.sample("row-1").unwrap_or_default()[Y];
    report.line("  and does not travel", (later - rest).abs(), 0.0, "pt");

    let mut play = Play::new(|_| ());
    let (x, y) = play.rt.find("row-1").unwrap_or_default();
    play.rt.pointer_move(x, y);
    play.rt.wheel(x, y, -1500.0);
    play.frames(120);
    let far = play.element("row-28").map(|e| (e.rect, e.visible));
    println!("     scrolled far down, row-28 is drawn at and visible in {far:?}");
    if let Some((_, [x, y, w, h])) = far {
        play.rt.pointer_down(x + w / 2.0, y + h / 2.0);
        play.rt.pointer_up(x + w / 2.0, y + h / 2.0);
        // A press reaches the state with the next frame.
        play.frames(1);
    }
    report.check(
        "  and takes the click there",
        play.rt.state.clicked == Some(28),
    );

    let mut play = Play::new(|_| ());
    play.change(Cause::Input, |s| {
        s.rows.remove(1);
        s.sidebar = false;
    });
    let mut lag = 0.0_f32;
    for _ in 0..30 {
        play.frames(1);
        let row = play.sample("row-2").unwrap_or_default();
        let main = play.sample("main").unwrap_or_default();
        lag = lag.max((row[W] - main[W]).abs());
    }
    report.line(
        "rows follow a closing sidebar's width at once",
        lag,
        POINTS,
        "pt",
    );
}

fn modes(report: &mut Report) {
    let first_frame = |motion: Motion, change: fn(&mut Stage), key: &str| {
        let mut play = Play::new(|s| s.motion = motion);
        play.change(Cause::Input, change);
        play.frames(1);
        play.sample(key)
    };
    let reduced = Motion::new(true, true);
    let off = Motion::new(false, false);

    for (name, motion) in [("system reduced", reduced), ("animations off", off)] {
        let aside = first_frame(motion, |s| s.sidebar = false, "aside");
        report.check(
            &format!("{name}: the sidebar is closed at once"),
            aside.is_none_or(|s| s[W] == 0.0),
        );
        let row = first_frame(
            motion,
            |s| {
                s.rows.remove(1);
            },
            "row-1",
        );
        report.check(
            &format!("{name}: a removed row is gone at once"),
            row.is_none(),
        );
        let added = first_frame(motion, |s| s.rows.insert(0, 90), "row-90");
        report.check(
            &format!("{name}: a new row is whole at once"),
            added.is_some_and(|s| s[OPACITY] == 1.0),
        );
        let below = first_frame(motion, |s| s.panel = true, "below");
        report.check(
            &format!("{name}: the panel is open at once"),
            below.is_some_and(|s| s[Y] == 28.0 + PANEL),
        );
    }

    let popup = first_frame(reduced, |s| s.popup = true, "popup-panel");
    report.check(
        "system reduced: popups still ease, as plain CSS does",
        popup.is_some_and(|s| s[OPACITY] < 0.1),
    );
    let popup = first_frame(off, |s| s.popup = true, "popup-panel");
    report.check(
        "animations off: popups are whole at once",
        popup.is_some_and(|s| s[OPACITY] == 1.0 && s[W] == 200.0),
    );
    let mut play = Play::new(|s| {
        s.motion = off;
        s.popup = true;
    });
    play.change(Cause::Input, |s| s.popup = false);
    play.frames(1);
    report.check("  and gone at once", play.sample("popup").is_none());
    let dialog = first_frame(off, |s| s.dialog = true, "dialog");
    report.check(
        "animations off: dialogs are whole at once",
        dialog == Some([DIALOG[0], DIALOG[1], DIALOG[2], DIALOG[3], 1.0]),
    );

    // The runtime's own idea of reduced motion must not reach the window.
    let mut play = Play::new(|s| s.motion = reduced);
    play.rt.set_system_reduced_motion(true);
    play.frames(2);
    play.change(Cause::Input, |s| s.popup = true);
    let opacity = track(&mut play, "popup-panel", 16, OPACITY, 0.0);
    report.curve(
        "with the system's switch on, popups keep Kisa's curve",
        &opacity,
        SHARE,
        "",
        tailwind(secs::POPUP),
    );
    let turning = |play: &Play| play.element("spinner").and_then(|e| e.loop_phase);
    let before = turning(&play);
    play.frames(10);
    println!("     spinner phase {before:?} then {:?}", turning(&play));
    report.check(
        "  and the spinner turns",
        before.is_some() && before != turning(&play),
    );
    let play = Play::new(|s| s.motion = off);
    report.check(
        "animations off: the spinner stands still",
        play.element("spinner").is_none() && play.element("spinner-still").is_some(),
    );
}
