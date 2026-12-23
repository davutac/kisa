//! A field that chooses one of a few values from a list.
//!
//! As on macOS, the list opens over the field with the chosen value on top of
//! it, and only falls below the field where the window has no room for that.

use crate::font;
use crate::icons::lucide::CHEVRON_DOWN;
use crate::island::still;
use crate::look::Look;
use crate::motion::secs;
use crate::paint::radius;
use crate::popup::popup_frame;
use crate::theme::pct;
use crate::ui::button::ring_shadow;
use crate::ui::popup_list::{PADDING, ROW, fit_height, list_panel, list_row, row_check, row_text};
use crate::ui::surface::{dimmed, field_fill, invalid_ring};
use rune::{Align, El, Side, Tx, col, icon, row, text};
use rune_headless::{FloatingPlacement, Placement, SelectOption, trigger_key};

/// Whether the list is open.
pub use rune_headless::SelectState;

const HEIGHT: f32 = 28.0;
const EDGE: f32 = 8.0;

pub struct Select {
    key: String,
    name: String,
    options: Vec<SelectOption>,
    current: Option<String>,
    placeholder: String,
    width: Option<f32>,
    full: bool,
    disabled: bool,
    invalid: bool,
}

impl Select {
    pub fn new(key: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            name: name.into(),
            options: Vec::new(),
            current: None,
            placeholder: String::new(),
            width: None,
            full: false,
            disabled: false,
            invalid: false,
        }
    }

    pub fn option(mut self, id: impl Into<String>, label: impl Into<String>) -> Self {
        self.options.push(SelectOption::new(id, label));
        self
    }

    pub fn options(mut self, options: impl IntoIterator<Item = SelectOption>) -> Self {
        self.options.extend(options);
        self
    }

    /// The id of the chosen option.
    pub fn current(mut self, id: Option<impl Into<String>>) -> Self {
        self.current = id.map(Into::into);
        self
    }

    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// A width of its own; otherwise it is as wide as the value.
    pub fn width(mut self, points: f32) -> Self {
        self.width = Some(points);
        self
    }

    /// `w-full`.
    pub fn full(mut self) -> Self {
        self.full = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }

    fn chosen(&self) -> Option<usize> {
        let id = self.current.as_deref()?;
        self.options.iter().position(|option| option.id() == id)
    }

    fn face(&self, look: Look) -> El {
        let theme = look.theme;
        let curve = look.motion.css_transition(secs::DEFAULT);
        let chosen = self.chosen().map(|at| self.options[at].label().to_owned());
        let ink = if chosen.is_some() {
            theme.foreground
        } else {
            theme.muted_foreground
        };
        let mut face = row()
            .h(HEIGHT)
            .min_w(0.0)
            .items_center()
            .gap(6.0)
            .pl(9.0)
            .pr(7.0)
            .radius(radius::MD)
            .fill(field_fill(look))
            .child(
                text(chosen.unwrap_or_else(|| self.placeholder.clone()))
                    .font(font::XS_RELAXED)
                    .color(ink)
                    .truncate()
                    .shrink()
                    .min_w(0.0)
                    .grow(1.0)
                    .a11y_hidden(),
            )
            .child(
                icon(&CHEVRON_DOWN, 14.0)
                    .color(theme.muted_foreground)
                    .a11y_hidden(),
            );
        if theme.dark {
            face = face
                .hover_fill(pct(theme.input, 0.5))
                .hover_motion(curve, curve);
        }
        if self.invalid {
            face = face.box_shadow(ring_shadow(2.0, invalid_ring(look)));
        }
        if let Some(width) = self.width {
            face = face.w(width);
        } else if self.full {
            face = face.w_full();
        }
        dimmed(look, face, self.disabled)
    }

    /// Where the list goes: over the field, or below it.
    fn placement(&self, look: Look) -> FloatingPlacement {
        let below = FloatingPlacement::new(Placement::BottomStart).gap(4.0);
        let Some(chosen) = self.chosen() else {
            return below;
        };
        #[expect(clippy::cast_precision_loss, reason = "a handful of rows")]
        let (chosen, count) = (chosen as f32, self.options.len() as f32);
        let to_middle = PADDING + ROW * (chosen + 0.5);
        let height = 2.0 * PADDING + ROW * count;
        // Before the field was ever laid out, trust that there is room.
        let fits = rune::memo::window_layout_with(&trigger_key(&self.key), move |rect| {
            let top = rect[1] + rect[3] / 2.0 - to_middle;
            top >= EDGE && top + height <= look.window.1 - EDGE
        })
        .unwrap_or(true);
        if fits {
            below.gap(-HEIGHT / 2.0 - to_middle).flip(false).fit(false)
        } else {
            below
        }
    }

    /// Returns the field and puts the open list into `layer`.
    pub fn build<S: 'static>(
        self,
        look: Look,
        state: &SelectState,
        lens: impl Fn(&mut S) -> &mut SelectState + 'static,
        on_choose: impl Fn(&mut S, &str, &mut Tx) + Clone + 'static,
        layer: &mut Vec<El>,
    ) -> El {
        let width =
            rune::memo::window_layout_with(&trigger_key(&self.key), |rect| rect[2]).unwrap_or(0.0);
        let frame = popup_frame(look, Side::Bottom, Align::Start).max_h(fit_height(look));
        rune_headless::Select::new(&self.key)
            .label(self.name.clone())
            .placeholder(self.placeholder.clone())
            .trigger(self.face(look))
            .floating(self.placement(look))
            .options(self.options.iter().cloned())
            .current(self.current.as_deref())
            .disabled(self.disabled)
            .open_state(state, lens)
            .popup_autofocus(true)
            .surface(frame)
            .rows_container(col().items_stretch())
            .wrap_rows(move |rows| still(list_panel(look, rows).min_w(width)))
            .render_option(move |option| {
                let mut row = list_row(look).pr(32.0).child(row_text(look, option.label));
                if option.selected {
                    row = row.child(row_check(look));
                }
                if option.disabled {
                    row = row.opacity(0.5);
                }
                row
            })
            .on_choose(on_choose)
            .build(layer)
    }
}
