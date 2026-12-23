//! The round button at the end of the footer. While nothing is pending it looks for an update. Once
//! there is one it fills, and leads through the download to the restart that installs it.

use super::tip::Tip;
use crate::data::updates;
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::UpdateStatus;
use kisa_kit::Look;
use kisa_kit::icons::{
    self, STROKE_SIDEBAR,
    lucide::{CHECK, DOWNLOAD, REFRESH_CW, ROTATE_CW},
};
use kisa_kit::motion::{TW_OUT, press_scale, secs};
use kisa_kit::theme::pct;
use rune::{Color, El, LineCap, Live, Shape, Side, Tx, canvas, el, row};

const SIZE: f32 = 32.0;
/// The download's ring, just inside the button.
const RING_RADIUS: f32 = 14.0;
const RING_STROKE: f32 = 1.5;
const RING_SECS: f32 = 0.3;

/// The share of the download the ring shows, which it eases to.
pub struct Ring(Live<[f32; 2]>);

impl Default for Ring {
    fn default() -> Self {
        Self(Live::new([0.0, 0.0]))
    }
}

enum View {
    Check { is_checking: bool },
    Download { version: String },
    Progress { percent: u8 },
    Install { version: String },
}

/// Nothing where updates are not supported.
fn view(ui: &Ui) -> Option<View> {
    Some(match ui.data.updates.status() {
        UpdateStatus::Unsupported => return None,
        UpdateStatus::Available { version } => View::Download {
            version: version.clone(),
        },
        UpdateStatus::Downloading { percent, .. } => View::Progress {
            percent: (*percent).min(100),
        },
        UpdateStatus::Ready { version } => View::Install {
            version: version.clone(),
        },
        UpdateStatus::Idle | UpdateStatus::Checking => View::Check {
            is_checking: ui.data.updates.is_checking(),
        },
    })
}

fn label(view: &View) -> String {
    match view {
        View::Check { is_checking: false } => "Check for updates".to_owned(),
        View::Check { is_checking: true } => "Checking for updates…".to_owned(),
        View::Download { version } => format!("Download update {version}"),
        View::Progress { percent } => format!("Downloading update ({percent}%)"),
        View::Install { version } => format!("Restart to install update {version}"),
    }
}

pub fn update_button(ui: &Ui, look: Look, layer: &mut Vec<El>) -> Option<El> {
    let view = view(ui)?;
    let theme = look.theme;
    let curve = look.motion.css_transition(secs::DEFAULT);
    let is_busy = matches!(
        view,
        View::Progress { .. } | View::Check { is_checking: true }
    );
    let hover = pct(theme.muted, 0.5);
    let (fill, hover, ink, hover_ink) = if matches!(view, View::Check { .. }) {
        let hover = theme.pick(theme.muted, hover);
        (
            Color::TRANSPARENT,
            hover,
            theme.muted_foreground,
            theme.foreground,
        )
    } else {
        let hover = theme.pick(pct(theme.sidebar_accent, 0.8), hover);
        let ink = theme.sidebar_accent_foreground;
        (theme.sidebar_accent, hover, ink, ink)
    };
    let inked = |el: El| {
        el.color(ink)
            .group_color(hover_ink)
            .group_motion(curve, curve)
    };

    let face = row()
        .key("update")
        .size(SIZE, SIZE)
        .radius(SIZE / 2.0)
        .items_center()
        .justify_center()
        .fill(fill)
        .hover_fill(hover)
        .hover_group_pointer()
        .hover_motion(curve, curve);
    let face = match &view {
        View::Check { is_checking } => {
            let art = inked(icons::stroke(&REFRESH_CW, 16.0, STROKE_SIDEBAR));
            let spin = is_checking.then(|| look.motion.spin_safe()).flatten();
            face.child(match spin {
                Some(spin) => art.key("turning").looping(spin),
                None => art.key("still"),
            })
        }
        View::Download { .. } => face.child(
            el().size(16.0, 16.0)
                .child(inked(icons::stroke(&DOWNLOAD, 16.0, STROKE_SIDEBAR)))
                .child(badge(6.0, theme.sidebar_accent, ink).pin(
                    None,
                    Some(-4.0),
                    Some(-4.0),
                    None,
                )),
        ),
        View::Progress { percent } => face
            .child(progress(ui, look, f32::from(*percent) / 100.0, ink))
            .child(inked(icons::stroke(&DOWNLOAD, 16.0, STROKE_SIDEBAR))),
        View::Install { .. } => face.child(
            el().size(16.0, 16.0)
                .child(inked(icons::stroke(&ROTATE_CW, 16.0, STROKE_SIDEBAR)))
                .child(
                    badge(10.0, theme.sidebar_accent, theme.sidebar_foreground)
                        .child(icons::stroke(&CHECK, 8.0, 3.0).color(theme.sidebar).pin(
                            Some(3.0),
                            Some(3.0),
                            None,
                            None,
                        ))
                        .pin(None, None, Some(-6.0), Some(-6.0)),
                ),
        ),
    };

    let label = label(&view);
    let button = rune_headless::Button::new(press_scale(face, look.motion))
        .label(label.clone())
        .aria_disabled(is_busy)
        .on_press(move |ui: &mut Ui, _: &mut Tx| match &view {
            View::Check { is_checking: false } => updates::check(ui, MAIN),
            View::Download { .. } => updates::download(ui),
            View::Install { version } => updates::install(ui, MAIN, version),
            View::Check { is_checking: true } | View::Progress { .. } => {}
        })
        .build();
    Some(Tip::new(Side::Top, label).on(ui, look, layer, "update", button))
}

/// A disc with a ring two points wide in the button's colour, which cuts it out of the icon.
fn badge(size: f32, cut: Color, fill: Color) -> El {
    let whole = size + 4.0;
    el().size(whole, whole)
        .child(el().size(whole, whole).radius(whole / 2.0).fill(cut))
        .child(el().size(size, size).radius(size / 2.0).fill(fill).pin(
            Some(2.0),
            Some(2.0),
            None,
            None,
        ))
}

fn progress(ui: &Ui, look: Look, share: f32, ink: Color) -> El {
    let ring = &ui.main().shell.update_ring.0;
    let to = [0.0, share];
    if ring.get() != to {
        ring.set(to);
    }
    let middle = SIZE / 2.0;
    // From the top and clockwise, as points: a full circle has no two ends for an arc.
    let points: Vec<[f32; 2]> = (0..=96_u8)
        .map(|step| {
            let (sin, cos) = (f32::from(step) / 96.0 * std::f32::consts::TAU).sin_cos();
            [middle + RING_RADIUS * sin, middle - RING_RADIUS * cos]
        })
        .collect();
    let draw = |points, ink| {
        let line = Shape::new().stroke_with(points, false, RING_STROKE, LineCap::Round, ink);
        canvas(line)
            .size(SIZE, SIZE)
            .pin(Some(0.0), Some(0.0), None, None)
            .inert()
            .a11y_hidden()
    };
    el().size(SIZE, SIZE)
        .pin(Some(0.0), Some(0.0), None, None)
        .child(draw(points.clone(), pct(ink, 0.2)))
        .child(
            draw(points, ink).live_trim(ring.smooth_with(look.motion.css_safe(RING_SECS, TW_OUT))),
        )
}
