//! One label as a pill in its colour.

use crate::ui::Ui;
use crate::windows::WindowId;
use kisa_contracts::LabelColor;
use kisa_kit::icons::lucide::X;
use kisa_kit::island::still;
use kisa_kit::motion::secs;
use kisa_kit::spinner::spinner;
use kisa_kit::{Look, font};
use rune::{El, IntoPressHandler, Tx, TxHandler, el, icon, row, text};

/// `max-w-56`.
const WIDEST: f32 = 224.0;
/// `px-2` and the 1px border, which has no colour of its own.
const EDGE: f32 = 9.0;
/// The Remove button with a gap of 2 before it, and the narrower end it leaves.
const BUTTON: f32 = 12.0;
const EDGE_WITH_BUTTON: f32 = 2.0 + BUTTON + 5.0;

/// A label's badge. `key` tells it from every other element of the window.
pub struct Badge {
    key: String,
    label: String,
    color: Option<LabelColor>,
    widest: f32,
    shrinks: bool,
    disabled: bool,
    is_removing: bool,
    press: Option<(String, TxHandler)>,
    remove: Option<(String, TxHandler)>,
}

impl Badge {
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            color: None,
            widest: WIDEST,
            shrinks: false,
            disabled: false,
            is_removing: false,
            press: None,
            remove: None,
        }
    }

    /// Without one it is grey.
    pub fn color(mut self, color: Option<&LabelColor>) -> Self {
        self.color = color.cloned();
        self
    }

    pub fn max_width(mut self, points: f32) -> Self {
        self.widest = points;
        self
    }

    /// Gives way where there is little room, and ends in "…".
    pub fn shrink(mut self) -> Self {
        self.shrinks = true;
        self
    }

    /// Its buttons rest.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// It is being taken away: a spinner stands where Remove was.
    pub fn removing(mut self, is_removing: bool) -> Self {
        self.is_removing = is_removing;
        self
    }

    /// Makes the label itself a button. `name` says what it does.
    pub fn on_press<M>(mut self, name: impl Into<String>, run: impl IntoPressHandler<M>) -> Self {
        self.press = Some((name.into(), run.into_tx_handler()));
        self
    }

    /// Adds the button that shows with the pointer or the focus. `name` is usually "Remove …".
    pub fn on_remove<M>(mut self, name: impl Into<String>, run: impl IntoPressHandler<M>) -> Self {
        self.remove = Some((name.into(), run.into_tx_handler()));
        self
    }

    pub fn build(self, ui: &Ui, win: WindowId, look: Look) -> El {
        let theme = look.theme;
        let hex = |hex: &str| rune::hex(hex);
        let fill = self.color.as_ref().and_then(|color| hex(&color.background));
        let ink = self.color.as_ref().and_then(|color| hex(&color.text));
        let fill = fill.unwrap_or(theme.muted);
        let ink = ink.unwrap_or(theme.muted_foreground);

        let hint = self
            .press
            .as_ref()
            .map_or_else(|| self.label.clone(), |(name, _)| name.clone());
        let mut words = text(self.label)
            .font(font::medium(font::XS))
            .color(ink)
            .truncate()
            .shrink()
            .min_w(0.0);
        if let Some((name, press)) = self.press {
            words = rune_headless::Button::new(words.key(format!("{}-open", self.key)))
                .label(name)
                .disabled(self.disabled)
                .on_press(press)
                .build()
                .focus_ring(1.0, 1.0, ink);
        }

        let mut badge = row()
            .key(self.key.clone())
            .h(20.0)
            .max_w(self.widest)
            .radius(10.0)
            .items_center()
            .pl(EDGE)
            .fill(fill)
            .help(hint);
        badge = if self.shrinks {
            badge.shrink().min_w(0.0)
        } else {
            badge
        };
        let Some((name, remove)) = self.remove else {
            return badge.pr(EDGE).child(words);
        };

        let state = ui.window(win).map(|window| &window.labels);
        let is_active =
            state.is_some_and(|labels| labels.active_badge.as_deref() == Some(&self.key));
        let shows = self.is_removing || is_active;
        let curve = look.motion.css_transition(secs::DEFAULT);
        let cross = if self.is_removing {
            spinner(look, 10.0).color(ink)
        } else {
            icon(&X, 10.0).color(ink)
        };
        let button = rune_headless::Button::new(
            row()
                .key(format!("{}-remove", self.key))
                .size(BUTTON, BUTTON)
                .radius(BUTTON / 2.0)
                .center()
                .focus_ring(1.0, 0.0, ink)
                .child(still(cross)),
        )
        .label(name.clone())
        .disabled(self.disabled || self.is_removing)
        .on_press(remove)
        .build()
        .help(name);
        // One slot for the button, the gap before it and the badge's end, so that one width moves
        // all three.
        let end = el()
            .h(BUTTON)
            .animated_changes()
            .animated_width(if shows { EDGE_WITH_BUTTON } else { EDGE }, curve)
            .child(
                el().absolute(2.0, 0.0)
                    .animated_changes()
                    .opacity(if shows { 1.0 } else { 0.0 })
                    .opacity_motion(curve)
                    .child(still(button)),
            );
        let (hovered, focused) = (self.key.clone(), self.key);
        badge
            .child(words)
            .child(end)
            .on_hover_change(move |ui: &mut Ui, inside, tx: &mut Tx| {
                activate(ui, win, &hovered, inside, tx);
            })
            .on_focus_within_change(move |ui: &mut Ui, inside, tx: &mut Tx| {
                activate(ui, win, &focused, inside && tx.focus_visible(), tx);
            })
    }
}

fn activate(ui: &mut Ui, win: WindowId, key: &str, is_active: bool, tx: &mut Tx) {
    let active = &mut ui.window_mut(win).labels.active_badge;
    if is_active {
        *active = Some(key.to_owned());
    } else if active.as_deref() == Some(key) {
        *active = None;
    } else {
        tx.live_only();
    }
}
