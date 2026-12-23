//! A colour to pick from a plane and a hue strip, or to type as `#rrggbb`.

use crate::look::Look;
use crate::paint::radius;
use crate::theme::pct;
use crate::ui::button::ring_shadow;
use crate::ui::input::{Input, field_font, put_text};
use crate::ui::{Give, Lens};
use rune::{Color, El, TextEdit, Tx, col, el};
use rune_headless::{ColorPicker as Headless, Hsv};
use std::f32::consts::{FRAC_PI_2, PI};
use std::rc::Rc;

const THUMB: f32 = 14.0;

/// The colour, and the text it is typed as.
pub struct ColorState {
    // Kept as hue, saturation and value: a grey has no hue of its own, and
    // the strip must not jump when the colour passes through one.
    hsv: Hsv,
    hex: TextEdit,
}

impl ColorState {
    /// `hex` is `#rrggbb`; anything else starts at black.
    pub fn new(hex: &str) -> Self {
        let hsv = opaque(hex).unwrap_or(Hsv {
            h: 0.0,
            s: 0.0,
            v: 0.0,
        });
        Self {
            hsv,
            hex: TextEdit::new(hsv.hex()),
        }
    }

    /// Follows a colour that was set elsewhere.
    pub fn set(&mut self, hex: &str) {
        if self.take(hex) {
            put_text(&mut self.hex, self.hsv.hex());
        }
    }

    pub fn hex(&self) -> String {
        self.hsv.hex()
    }

    pub fn color(&self) -> Color {
        self.hsv.to_color()
    }

    fn take(&mut self, hex: &str) -> bool {
        let next = opaque(hex).filter(|next| next.hex() != self.hsv.hex());
        if let Some(next) = next {
            self.hsv = next.keep_hue(self.hsv);
        }
        next.is_some()
    }
}

/// Labels are opaque: a colour with alpha, or a short one, is refused.
fn opaque(hex: &str) -> Option<Hsv> {
    let hex = hex.trim();
    let digits = hex.strip_prefix('#')?;
    if digits.len() == 6 && digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        Hsv::from_hex(hex)
    } else {
        None
    }
}

/// What goes into the popover: the plane, the hue strip and the field.
/// `on_change` gets the colour as lowercase `#rrggbb`.
pub fn color_panel<S: 'static>(
    look: Look,
    key: &str,
    state: &ColorState,
    lens: impl Fn(&mut S) -> &mut ColorState + 'static,
    on_change: impl Fn(&mut S, String, &mut Tx) + 'static,
) -> El {
    let lens: Lens<S, ColorState> = Rc::new(lens);
    let change: Give<S, String> = Rc::new(on_change);
    let set = {
        let (lens, change) = (Rc::clone(&lens), Rc::clone(&change));
        move |s: &mut S, hsv: Hsv, tx: &mut Tx| {
            let state = lens(s);
            let before = state.hex();
            state.hsv = hsv;
            let hex = state.hex();
            if hex != before {
                put_text(&mut state.hex, hex.clone());
                change(s, hex, tx);
            }
        }
    };
    let hsv = state.hsv;
    let picker = Headless::new(hsv)
        .on_change(set.clone())
        .on_commit(set.clone())
        .on_cancel(set);
    let (edited, typed) = (Rc::clone(&lens), lens);
    let field = Input::new(format!("{key}-hex"), &state.hex)
        .name("Hex color")
        .font(field_font(look).mono())
        .on_edit(move |s: &mut S| &mut edited(s).hex)
        .on_change(move |s: &mut S, tx: &mut Tx| {
            let state = typed(s);
            let text = state.hex.text.clone();
            if state.take(&text) {
                let hex = state.hex();
                change(s, hex, tx);
            }
        })
        .build(look);
    picker.wire_group(
        col()
            .key(key.to_owned())
            .items_stretch()
            .gap(8.0)
            .child(picker.wire_plane(plane(look, key, hsv)))
            .child(picker.wire_hue(strip(look, key, hsv)))
            .child(field),
        None,
    )
}

fn pure(hue: f32) -> Color {
    Hsv {
        h: hue,
        s: 1.0,
        v: 1.0,
    }
    .to_color()
}

fn plane(look: Look, key: &str, hsv: Hsv) -> El {
    let key = format!("{key}-plane");
    let layer = || {
        el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .radius(radius::MD)
            .inert()
    };
    el().h(144.0)
        .w_full()
        .radius(radius::MD)
        .fill(pure(hsv.h))
        .no_focus_ring()
        .child(layer().linear_gradient(
            FRAC_PI_2,
            [(0.0, Color::WHITE), (1.0, Color::WHITE.alpha(0.0))],
        ))
        .child(layer().linear_gradient(PI, [(0.0, Color::BLACK.alpha(0.0)), (1.0, Color::BLACK)]))
        .child(thumb(look, &key, hsv.to_color(), [hsv.s, 1.0 - hsv.v]))
        .key(key)
}

fn strip(look: Look, key: &str, hsv: Hsv) -> El {
    let key = format!("{key}-hue");
    let rainbow = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0].map(|sixth| {
        // The last stop is red again; a hue of 360 would do too, but may wrap.
        (sixth / 6.0, pure((sixth * 60.0) % 360.0))
    });
    el().h(12.0)
        .w_full()
        .radius(6.0)
        .no_focus_ring()
        .linear_gradient(FRAC_PI_2, rainbow)
        .child(thumb(look, &key, pure(hsv.h), [hsv.h / 360.0, 0.5]))
        .key(key)
}

/// `at` is where its middle sits, as shares of the box. The ring shows on it
/// while the slider keyed `slider` has the focus.
fn thumb(look: Look, slider: &str, color: Color, at: [f32; 2]) -> El {
    el().absolute_frac(at[0], at[1])
        .ml(-THUMB / 2.0)
        .mt(-THUMB / 2.0)
        .w(THUMB)
        .h(THUMB)
        .radius(THUMB / 2.0)
        .fill(color)
        .border(2.0, Color::WHITE)
        .box_shadow(ring_shadow(1.0, Color::BLACK.alpha(0.3)))
        .box_shadow(rune::Shadow {
            y: 1.0,
            blur: 2.0,
            ..ring_shadow(0.0, Color::BLACK.alpha(0.3))
        })
        .focus_ring_for(slider.to_owned(), 2.0, 0.0, look.theme.ring)
        .inert()
        .a11y_hidden()
}

/// The dot that shows a colour on a button.
pub fn swatch(look: Look, color: Color) -> El {
    el().w(THUMB)
        .h(THUMB)
        .radius(THUMB / 2.0)
        .fill(color)
        .border(1.0, pct(look.theme.foreground, 0.15))
        .a11y_hidden()
}
