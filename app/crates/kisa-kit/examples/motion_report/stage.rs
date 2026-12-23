//! One window holding every moving part, and the ways a change can reach it.

use kisa_kit::collapse::{collapsible_height, collapsible_width};
use kisa_kit::glide::{glide_row, glide_stack};
use kisa_kit::island::{entrance, shown};
use kisa_kit::motion::{TW, secs};
use kisa_kit::motion::{press_scale, pulse};
use kisa_kit::popup::{dialog_backdrop, dialog_layer, dialog_panel, popup_shell};
use kisa_kit::scroll_fade::{EdgeFades, FadeSize, scroll_fade_y};
use kisa_kit::spinner::spinner;
use kisa_kit::{Look, Motion, Theme, fonts, window_root};
use rune::live::Live;
use rune::{
    Align, App, AppSpec, Color, ColorScheme, Cx, El, ElementInfo, Env, Runtime, ScrollSpec, Side,
    Transition, Tx, col, el, row,
};
use std::f32::consts::FRAC_PI_2;

pub const SIDEBAR: f32 = 264.0;
pub const PANEL: f32 = 138.0;
pub const ROW: f32 = 64.0;
/// Frames per second, as the recordings of the Electron app.
pub const FPS: f64 = 120.0;

/// The settings dialog of the reference recording.
pub const DIALOG: [f32; 4] = [24.0, 54.0, 852.0, 562.0];

pub struct Stage {
    pub motion: Motion,
    pub sidebar: bool,
    pub panel: bool,
    pub popup: bool,
    pub dialog: bool,
    pub rows: Vec<u32>,
    pub list: u32,
    pub clicked: Option<u32>,
    /// State-driven opacity, offset, scale and turn on one element.
    pub moved: bool,
    pub tracks: Tracks,
    pub fades: EdgeFades,
    pub on_go: fn(&mut Stage),
}

/// A colour that follows state on a CSS curve, through a live handle.
pub struct Tracks {
    pub fill: Live<Color>,
}

impl Default for Tracks {
    fn default() -> Self {
        Self {
            fill: Live::new(OFF),
        }
    }
}

pub const OFF: Color = Color::BLACK;
pub const ON: Color = Color::WHITE;

impl Default for Stage {
    fn default() -> Self {
        Self {
            motion: Motion::new(true, false),
            sidebar: true,
            panel: false,
            popup: false,
            dialog: false,
            rows: (0..40).collect(),
            list: 0,
            clicked: None,
            moved: false,
            tracks: Tracks::default(),
            fades: EdgeFades::default(),
            on_go: |_| (),
        }
    }
}

fn mail_list(stage: &Stage, look: Look) -> El {
    let rows = stage.rows.iter().zip(0_u16..).map(|(&id, place)| {
        glide_row(
            look,
            format!("row-{id}"),
            f32::from(place) * ROW,
            ROW,
            el().key(format!("row-{id}-content"))
                .on_press(move |s: &mut Stage| s.clicked = Some(id)),
        )
    });
    let height = f32::from(u16::try_from(stage.rows.len()).unwrap_or(u16::MAX)) * ROW;

    let scroller = col()
        .key("scroller")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(glide_stack(format!("list-{}", stage.list), height).children(rows));
    scroll_fade_y(
        look,
        scroller,
        stage.fades,
        [FadeSize::Auto; 2],
        |s: &mut Stage| &mut s.fades,
    )
}

/// One of each control motion.
fn controls(stage: &Stage, look: Look) -> El {
    let curve = look.motion.css_transition(secs::DEFAULT);
    let button = el().size(40.0, 28.0).on_press(|_: &mut Stage| ());

    row()
        .child(press_scale(button.key("press"), look.motion))
        .child(
            el().key("hover")
                .size(40.0, 28.0)
                .fill(OFF)
                .hover_fill(ON)
                .hover_motion(curve, curve),
        )
        .child(
            el().key("hover-instant")
                .size(40.0, 28.0)
                .fill(OFF)
                .hover_fill(ON),
        )
        .child(
            el().key("fill-state")
                .size(10.0, 28.0)
                .fill(if stage.moved { ON } else { OFF }),
        )
        .child(
            el().key("fill-live")
                .size(10.0, 28.0)
                .live_fill(stage.tracks.fill.smooth_with(curve)),
        )
        .child(shown(
            el().key("shown").size(10.0, 28.0),
            stage.moved,
            curve,
        ))
        .child(
            el().key("slides")
                .size(10.0, 10.0)
                .animated_changes()
                .offset(if stage.moved { 12.0 } else { 0.0 }, 0.0)
                .offset_motion(curve),
        )
        .child(
            el().key("slides-bare")
                .size(10.0, 10.0)
                .offset(if stage.moved { 12.0 } else { 0.0 }, 0.0)
                .offset_motion(curve),
        )
        .child(
            el().key("scales")
                .size(100.0, 10.0)
                .animated_changes()
                .scale(if stage.moved { 0.5 } else { 1.0 })
                .scale_motion(curve),
        )
        .child(
            el().key("turns")
                .size(100.0, 10.0)
                .animated_changes()
                .rotate(if stage.moved { FRAC_PI_2 } else { 0.0 })
                .rotate_motion(curve),
        )
        .child(spinner(look, 16.0))
        .child(pulse(el().key("pulse").size(10.0, 10.0), look.motion))
        .children(stage.moved.then(|| {
            entrance(
                el().key("entrance").size(10.0, 10.0),
                Transition::offset(0.0, 8.0).combined(Transition::opacity()),
                look.motion.motion_tween(secs::DEFAULT),
                el(),
            )
        }))
}

fn view(stage: &Stage, cx: &mut Cx<Stage>) -> El {
    let look = Look {
        theme: Theme::dark(),
        motion: stage.motion,
        ..Look::read(cx, ColorScheme::Dark, true)
    };
    let sidebar = collapsible_width(
        stage.sidebar,
        SIDEBAR,
        look.motion.motion_tween(secs::SIDEBAR),
        col().key("sidebar-panel"),
    );
    let panel = collapsible_height(
        stage.panel,
        look.motion.css_safe(secs::DEFAULT, TW),
        el().key("panel-content").h(PANEL),
    );
    let main = col()
        .key("main")
        .h_full()
        .grow(1.0)
        .min_w(0.0)
        .child(
            row()
                .child(el().key("anchor").size(40.0, 28.0))
                .child(
                    el().key("go")
                        .size(40.0, 28.0)
                        .on_press(|s: &mut Stage| (s.on_go)(s)),
                )
                .child(controls(stage, look))
                .child(
                    el().key("plain")
                        .size(if stage.panel { 90.0 } else { 40.0 }, 28.0),
                ),
        )
        .child(panel.key("panel"))
        .child(el().key("below").h(10.0).w_full())
        .children(stage.popup.then(|| el().key("newcomer").size(10.0, 10.0)))
        .child(mail_list(stage, look));

    let mut overlays = Vec::new();
    if stage.popup {
        overlays.push(
            popup_shell(
                look,
                Side::Bottom,
                Align::Start,
                col().key("popup-panel").size(200.0, 100.0),
            )
            .key("popup")
            .anchored("anchor", Side::Bottom, Align::Start, 4.0),
        );
    }
    rune_headless::Dialog::new("settings")
        .open(stage.dialog)
        .scrim(dialog_backdrop(look))
        .layer_box(dialog_layer(look))
        .content_key("dialog")
        .content(dialog_panel(col().size(DIALOG[2], DIALOG[3])))
        .on_close(|s: &mut Stage| s.dialog = false)
        .build(&mut overlays);

    let base = row().child(sidebar.key("aside")).child(main);
    window_root(cx, look, base, overlays)
}

/// Where a change comes from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cause {
    /// The user pressed something in this window.
    Input,
    /// Data arrived, and the handler asked for motion.
    Animated,
    /// Data arrived, and nobody asked.
    Bare,
}

/// `[x, y, w, h, opacity]` of one element as drawn.
pub type Sample = [f32; 5];

pub struct Play {
    pub rt: Runtime<Stage>,
}

impl Play {
    pub fn new(set: impl FnOnce(&mut Stage)) -> Self {
        let mut stage = Stage::default();
        set(&mut stage);
        // The reference window. Its settings dialog sits 54 from the top of
        // 670, so it is centred.
        let spec = fonts::with_fonts(AppSpec::without_init("Stage", (900.0, 670.0), view));
        let mut rt = App::new(spec)
            .with_state(stage)
            .headless_runtime((900.0, 670.0), Env::new(true, 2.0));
        for _ in 0..4 {
            rt.frame(1.0 / FPS);
        }
        Self { rt }
    }

    pub fn change(&mut self, cause: Cause, change: fn(&mut Stage)) {
        match cause {
            Cause::Input => {
                self.rt.update(move |s, tx: &mut Tx| {
                    s.on_go = change;
                    tx.live_only();
                });
                let (x, y) = self.rt.find("go").expect("the button is on stage");
                self.rt.pointer_down(x, y);
                self.rt.pointer_up(x, y);
            }
            Cause::Animated => self.rt.update(move |s, tx| {
                change(s);
                tx.animated();
            }),
            Cause::Bare => self.rt.update(move |s, _| change(s)),
        }
    }

    pub fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.rt.frame(1.0 / FPS);
        }
    }

    pub fn element(&self, key: &str) -> Option<ElementInfo> {
        self.rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
    }

    pub fn sample(&self, key: &str) -> Option<Sample> {
        let ([x, y, w, h], opacity) = self.rt.presented(key)?;
        Some([x, y, w, h, opacity])
    }

    /// The next `count` frames of `key`.
    pub fn record(&mut self, key: &str, count: usize) -> Vec<Option<Sample>> {
        (0..count)
            .map(|_| {
                self.frames(1);
                self.sample(key)
            })
            .collect()
    }
}
