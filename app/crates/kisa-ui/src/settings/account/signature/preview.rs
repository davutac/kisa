//! The signature as mail will carry it, in a web view that reaches no network.

use super::controls::{Choice, section_title, segments};
use super::{Editor, edit, editor, of_ticket, scrolling, ticket};
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_html::{ColorScheme, MessageDocument};
use kisa_kit::icons::lucide::{MOON, SUN};
use kisa_kit::icons::stroke;
use kisa_kit::island::shown;
use kisa_kit::motion::secs;
use kisa_kit::paint::radius;
use kisa_kit::scroll_fade::FadeSize;
use kisa_kit::theme::pct;
use kisa_kit::ui::switch::Switch;
use kisa_kit::{Look, font};
use kisa_shared::signature::{compile_signature, compile_signature_with_image, is_signature_empty};
use kisa_webview::{Appearance, Document, Event, Images, MIN_HEIGHT, MessageView, Script};
use rune::{Color, El, Tx, col, el, row, text};

/// About as wide as the sheet's inside. The view measures itself again once it is on screen.
const WIDTH: f32 = 340.0;

/// The dark sheet of a message.
const DARK_SHEET: u32 = 0x17_17_17;

pub(super) struct Preview {
    pub is_empty: bool,
    is_dark: bool,
    view: Option<MessageView>,
    height: f32,
    /// What the view shows, to load nothing twice.
    loaded: Option<(String, bool)>,
}

impl Default for Preview {
    fn default() -> Self {
        Self::new(false)
    }
}

impl Preview {
    pub fn new(is_dark: bool) -> Self {
        Self {
            is_empty: true,
            is_dark,
            view: None,
            height: MIN_HEIGHT,
            loaded: None,
        }
    }
}

/// Shows the draft as it is now.
pub(super) fn refresh(ui: &mut Ui) {
    let draft = &editor(ui).draft;
    let (signature, _) = draft.signature();
    let picture = draft.picture.as_ref();
    let shown = picture.and_then(|picture| picture.shown.as_ref());
    let html = match shown {
        Some(shown) => compile_signature_with_image(&signature, &shown.data_url),
        None => compile_signature(&signature),
    }
    .html;
    let preview = &mut editor(ui).preview;
    preview.is_empty = is_signature_empty(&signature);
    let wanted = (html, preview.is_dark);
    if preview.is_empty {
        // Its place on the sheet is taken by a line of text; the next signature starts anew.
        preview.view = None;
        preview.loaded = None;
        return;
    }
    if preview.loaded.as_ref() == Some(&wanted) {
        return;
    }
    let is_dark = preview.is_dark;
    let view = match preview.view.clone() {
        Some(view) => view,
        None => new_view(ui),
    };
    view.set_appearance(if is_dark {
        Appearance::Dark
    } else {
        Appearance::Light
    });
    view.load(document(&wanted.0, is_dark));
    let preview = &mut editor(ui).preview;
    preview.view = Some(view);
    preview.loaded = Some(wanted);
}

fn document(html: &str, is_dark: bool) -> Document {
    let surface = if is_dark {
        ColorScheme::Dark
    } else {
        ColorScheme::Light
    };
    let signature = MessageDocument::signature(html, surface);
    signature.scripts.into_iter().fold(
        Document::new(signature.html, Images::Blocked),
        |document, script| document.script(Script::new(script.name, script.body)),
    )
}

fn new_view(ui: &mut Ui) -> MessageView {
    let ticket = ticket(ui);
    let post = ui.poster(MAIN);
    MessageView::new(WIDTH, move |event| {
        // A pressed link leads nowhere here.
        if let Event::HeightChanged { height, .. } = event {
            post(Box::new(move |ui, _| {
                if let Some(editor) = of_ticket(ui, ticket) {
                    editor.preview.height = height;
                }
            }));
        }
    })
}

pub(super) fn pane(look: Look, zoom: f32, editor: &Editor) -> El {
    let theme = look.theme;
    let preview = &editor.preview;
    let icon = |art| stroke(art, 14.0, 2.0);
    let surfaces = segments(
        look,
        "Preview background",
        preview.is_dark,
        false,
        vec![
            Choice::new(false, "Light preview").face(icon(&SUN)).help(),
            Choice::new(true, "Dark preview").face(icon(&MOON)).help(),
        ],
        |ui, is_dark| {
            self::editor(ui).preview.is_dark = is_dark;
            refresh(ui);
        },
    );
    let replies = "Include on replies & forwards";
    let include = editor.draft.include_on_replies;
    let content = col()
        .items_stretch()
        .gap(12.0)
        .padding(16.0)
        .child(
            row()
                .min_h(28.0)
                .items_center()
                .justify_between()
                .gap(12.0)
                .child(section_title(look, "Preview").role("heading").level(3))
                .child(surfaces),
        )
        .child(sheet(look, zoom, preview))
        .child(
            row()
                .items_center()
                .justify_between()
                .gap(12.0)
                .child(text(replies).font(font::XS).color(theme.popover_foreground))
                .child(
                    Switch::new("signature-replies", replies, include)
                        .disabled(editor.is_saving)
                        .on_toggle(move |ui: &mut Ui, _: &mut Tx| {
                            edit(ui, |draft| draft.include_on_replies = !include);
                        })
                        .build(look),
                ),
        );
    col()
        .items_stretch()
        .role("region")
        .label("Preview")
        .fill(pct(theme.muted, 0.4))
        .child(
            scrolling(
                look,
                "signature-preview",
                &editor.preview_scroll,
                // A fade reaches the sheet but not the web view on it.
                FadeSize::Points(0.0),
                |editor| &mut editor.preview_scroll,
                content,
            )
            .grow(1.0),
        )
}

fn sheet(look: Look, zoom: f32, preview: &Preview) -> El {
    // Tailwind's neutral-400 and neutral-500.
    let muted = rune::oklch(if preview.is_dark { 0.708 } else { 0.556 }, 0.0, 0.0);
    let line = |words: &'static str| text(words).font(font::XS).color(muted).wrap();
    let sheet = col().items_stretch().grow(1.0).px(17.0).py(15.0);
    if let Some(view) = &preview.view {
        view.set_zoom(zoom);
        view.set_backdrop(if preview.is_dark {
            Color::srgb(DARK_SHEET)
        } else {
            Color::WHITE
        });
    }
    let sheet = match &preview.view {
        Some(view) if !preview.is_empty => row()
            .key("signature-sheet")
            .items_stretch()
            // It lays out what is in it in a row, so the sheet is its one child.
            .scroll_x()
            .child(
                sheet
                    .min_w(0.0)
                    .child(line("Thanks for the update — see you Thursday.").mb(12.0))
                    .child(view.element(preview.height)),
            ),
        _ => sheet.child(line(
            "Add your name, an image or links to see your signature here.",
        )),
    };
    // One colour fades into the other. Neither may lie under the other, or it would shine through at
    // the edge.
    let paper = |fill: Color, is_shown: bool| {
        shown(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(radius::LG)
                .fill(fill)
                .border(1.0, look.theme.border)
                .inert(),
            is_shown,
            look.motion.css_transition(secs::DEFAULT),
        )
    };
    col()
        .items_stretch()
        .min_h(144.0)
        .radius(radius::LG)
        // The margins keep the signature clear of the corners. A rounded clip would hide it while the
        // page is scrolled: see `corners_over`.
        .clip_x()
        .clip_y()
        .child(paper(Color::WHITE, !preview.is_dark))
        .child(paper(Color::srgb(DARK_SHEET), preview.is_dark))
        .child(sheet)
}
