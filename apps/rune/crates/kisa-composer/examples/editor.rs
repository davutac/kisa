//! The message editor on its own, to look at and to type in:
//!
//!   cargo run -p kisa-composer --example editor
//!   cargo run -p kisa-composer --example editor -- --snap out.png --scene letter-dark --size 602x700 --scale 2

use std::rc::Rc;

use kisa_composer::{ComposerDoc, EditorColors, EditorOptions, composer_editor};
use rune::{
    App, AppSpec, Color, ColorScheme, Cx, El, FontSmoothing, Pixels, ScrollSpec, Spring, col,
    oklch, oklcha,
};

struct State {
    scheme: ColorScheme,
    doc: ComposerDoc,
}

const LETTER: &str = include_str!("letter.html");
const REPLY: &str = "<p>Thanks, Jonas. I will send round three tomorrow.</p>";

/// The kit has these for the app. They are repeated here so this runs without it.
static FONTS: &[&[u8]] = &[
    include_bytes!("../../kisa-kit/assets/fonts/geist-latin-wght-normal.woff2"),
    include_bytes!("../../kisa-kit/assets/fonts/geist-mono-latin-wght-normal.woff2"),
];

fn light() -> EditorColors {
    EditorColors {
        text: oklch(0.145, 0.0, 0.0),
        muted: oklch(0.928, 0.003, 260.0),
        muted_text: oklch(0.49, 0.0, 0.0),
        border: oklch(0.922, 0.0, 0.0),
        primary: oklch(0.205, 0.0, 0.0),
        selection: Color::srgb(0xb3_d7_ff),
    }
}

fn dark() -> EditorColors {
    EditorColors {
        text: oklch(0.985, 0.0, 0.0),
        muted: oklch(0.269, 0.0, 0.0),
        muted_text: Color::srgb(0xa0_a0_a5),
        border: oklcha(1.0, 0.0, 0.0, 0.05),
        primary: oklch(0.922, 0.0, 0.0),
        selection: Color::srgb(0x3f_63_8b),
    }
}

/// Stands in for an attached image.
fn stripes(id: &str) -> Option<Pixels> {
    let shade = |at: u32| {
        if (at / 40).is_multiple_of(2) {
            [200, 120, 80, 255]
        } else {
            [80, 120, 200, 255]
        }
    };
    (id == "1").then(|| {
        Pixels::from_rgba(
            480,
            160,
            (0..480 * 160).flat_map(|at| shade(at % 480)).collect(),
        )
    })
}

fn view(state: &State, cx: &mut Cx<State>) -> El {
    let (colors, card) = match state.scheme {
        ColorScheme::Dark => (dark(), oklch(0.205, 0.0, 0.0)),
        _ => (light(), Color::WHITE),
    };
    let options = EditorOptions {
        find_image: Some(Rc::new(stripes)),
        width: cx.window_size().0 - 34.0,
        ..EditorOptions::new(colors)
    };
    let editor = composer_editor(
        "body",
        &state.doc,
        &options,
        |state: &mut State| &mut state.doc,
        |_, _| {},
    );
    col().fill(card).motion(Spring::NONE).child(
        col()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(col().px(17.0).py(8.0).child(editor.autofocus())),
    )
}

fn show(state: &mut State, html: &str, scheme: ColorScheme) {
    state.doc = ComposerDoc::new(html);
    state.scheme = scheme;
}

fn main() {
    let spec = AppSpec {
        scenes: &[
            ("empty-light", |state| show(state, "", ColorScheme::Light)),
            ("empty-dark", |state| show(state, "", ColorScheme::Dark)),
            ("reply-light", |state| {
                show(state, REPLY, ColorScheme::Light)
            }),
            ("reply-dark", |state| show(state, REPLY, ColorScheme::Dark)),
            ("letter-light", |state| {
                show(state, LETTER, ColorScheme::Light)
            }),
            ("letter-dark", |state| {
                show(state, LETTER, ColorScheme::Dark)
            }),
            ("selected-light", |state| {
                show(state, LETTER, ColorScheme::Light);
                state.doc.edit_mut().set_selection(3, 160);
            }),
        ],
        fonts: FONTS,
        families: ("Geist", "Geist Mono, ui-monospace"),
        ..AppSpec::new(
            "Kisa editor",
            (602.0, 700.0),
            || State {
                scheme: ColorScheme::Light,
                doc: ComposerDoc::new(LETTER),
            },
            view,
        )
    };
    App::new(spec).font_smoothing(FontSmoothing::Off).run();
}
