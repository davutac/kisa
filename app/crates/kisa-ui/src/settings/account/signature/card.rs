//! The card: layout and accent, image, details, links and a note.

use super::super::super::rows::{FieldLook, field, quiet};
use super::controls::{TextRow, caption, labelled, section, section_title, wired, words};
use super::draft::is_bad_link;
use super::{Editor, edit, editor, items, picture, scrolling};
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{
    Account, MAX_SIGNATURE_COMPANY_LENGTH, MAX_SIGNATURE_NAME_LENGTH, MAX_SIGNATURE_NOTE_LENGTH,
    MAX_SIGNATURE_ROLE_LENGTH, MAX_SIGNATURE_URL_LENGTH, SignatureLayout,
};
use kisa_kit::icons::lucide::{CHEVRON_DOWN, PIPETTE, ROTATE_CCW};
use kisa_kit::icons::stroke;
use kisa_kit::paint::radius;
use kisa_kit::scroll_fade::FadeSize;
use kisa_kit::theme::pct;
use kisa_kit::ui::button::{Button, Variant};
use kisa_kit::ui::color_picker::{color_panel, swatch};
use kisa_kit::ui::input::Input;
use kisa_kit::ui::popover::Popover;
use kisa_kit::ui::toggle::toggle_group;
use kisa_kit::{Look, font};
use kisa_webview::appkit::color_sampler::sample_color;
use rune::{Align, Color, El, Tx, col, el, row, text};
use rune_headless::Toggle;

const LAYOUTS: [(SignatureLayout, &str); 3] = [
    (SignatureLayout::Split, "Split"),
    (SignatureLayout::Stacked, "Stacked"),
    (SignatureLayout::Minimal, "Minimal"),
];

pub(super) fn form(ui: &Ui, look: Look, account: &Account, layer: &mut Vec<El>) -> El {
    let editor = &ui.main().settings.view.account.signature;
    let note = col()
        .items_stretch()
        .gap(10.0)
        .child(
            row()
                .min_h(24.0)
                .items_center()
                .child(section_title(look, "Footer note")),
        )
        .child(field(
            look,
            wired(
                Input::new("signature-note", &editor.draft.note)
                    .name("Footer note")
                    .spellcheck()
                    .placeholder("A tagline, pronouns or an office address"),
                |draft| Some(&mut draft.note),
            ),
            FieldLook {
                max: MAX_SIGNATURE_NOTE_LENGTH,
                disabled: editor.is_saving,
                area: Some((64.0, 240.0)),
                ..FieldLook::default()
            },
        ));
    let form = col()
        .items_stretch()
        .gap(24.0)
        .px(20.0)
        .pt(16.0)
        .pb(20.0)
        .child(section(
            look,
            "Layout",
            None,
            vec![layouts(look, editor), accent(look, editor, layer)],
        ))
        .child(section(
            look,
            "Image",
            None,
            vec![picture::form(look, editor)],
        ))
        .child(section(
            look,
            "Details",
            None,
            vec![details(look, editor, account)],
        ))
        .child(items::form(look, editor, account, layer))
        .child(note);
    scrolling(
        look,
        "signature-form",
        &editor.form_scroll,
        FadeSize::Auto,
        |editor| &mut editor.form_scroll,
        form,
    )
}

// ---------------------------------------------------------------- Layout

fn layouts(look: Look, editor: &Editor) -> El {
    let theme = look.theme;
    let tiles = LAYOUTS.map(|(layout, name)| {
        let is_on = editor.draft.layout == layout;
        let ink = if is_on {
            theme.foreground
        } else {
            theme.muted_foreground
        };
        let face = col()
            .key(format!("signature-layout-{name}"))
            .items_start()
            .gap(6.0)
            .px(13.0)
            .py(11.0)
            .grow(1.0)
            .flex_basis(0.0)
            .min_w(0.0)
            .radius(radius::MD)
            .border(
                1.0,
                if is_on {
                    pct(theme.foreground, 0.25)
                } else {
                    theme.border
                },
            )
            .fill(if is_on {
                theme.muted
            } else {
                pct(theme.muted, 0.4)
            })
            .focus_ring(2.0, 0.0, theme.ring)
            .child(glyph(layout, ink).a11y_hidden())
            .child(words(name).color(ink).a11y_hidden());
        let face = if is_on {
            face
        } else {
            face.hover_fill(theme.muted)
        };
        Toggle::new(is_on, face)
            .label(name)
            .disabled(editor.is_saving)
            .on_toggle_tx(move |ui: &mut Ui, _: &mut Tx| {
                edit(ui, |draft| draft.layout = layout);
            })
            .build()
    });
    let group = toggle_group("Signature layout")
        .items_stretch()
        .gap(8.0)
        .children(tiles);
    if editor.is_saving {
        group.opacity(0.5)
    } else {
        group
    }
}

/// A small drawing of where a layout puts the image, the rule and the text.
fn glyph(layout: SignatureLayout, ink: Color) -> El {
    let bar = |width: f32, height: f32, strength: f32| {
        el().w(width)
            .h(height)
            .radius(height / 2.0)
            .fill(pct(ink, strength))
    };
    let lines = || {
        col()
            .items_start()
            .gap(3.0)
            .child(bar(28.0, 3.0, 0.8))
            .child(bar(20.0, 3.0, 0.4))
            .child(bar(24.0, 3.0, 0.4))
    };
    match layout {
        SignatureLayout::Split => row()
            .h(28.0)
            .items_center()
            .gap(6.0)
            .child(bar(16.0, 16.0, 0.5))
            .child(el().w(1.0).h(20.0).fill(pct(ink, 0.4)))
            .child(lines()),
        SignatureLayout::Stacked => col()
            .h(28.0)
            .items_start()
            .justify_center()
            .gap(3.0)
            .child(bar(8.0, 8.0, 0.5))
            .child(lines()),
        SignatureLayout::Minimal => col()
            .h(28.0)
            .items_start()
            .justify_center()
            .gap(4.0)
            .child(el().w(36.0).h(1.0).fill(pct(ink, 0.4)))
            .child(lines()),
    }
}

// ---------------------------------------------------------------- Accent

fn set_accent(ui: &mut Ui, hex: Option<String>) {
    edit(ui, |draft| draft.accent = hex);
}

fn accent(look: Look, editor: &Editor, layer: &mut Vec<El>) -> El {
    let theme = look.theme;
    let accent = editor.draft.accent.as_deref();
    let color = accent.and_then(rune::hex);
    let mark = match color {
        Some(color) => swatch(look, color),
        None => el()
            .w(14.0)
            .h(14.0)
            .radius(radius::SM)
            .fill(theme.muted)
            .border(1.0, theme.border),
    };
    let label = text(accent.unwrap_or("Default").to_owned()).color(theme.foreground);
    let label = if accent.is_some() {
        label.font(font::medium(font::XS).mono())
    } else {
        label.font(font::medium(font::XS))
    };
    let trigger = Button::new("signature-accent")
        .name("Pick accent color")
        .variant(Variant::Outline)
        .disabled(editor.is_saving)
        .child(
            row()
                .items_center()
                .gap(4.0)
                .child(mark)
                .child(label)
                .a11y_hidden(),
        )
        .child(
            stroke(&CHEVRON_DOWN, 14.0, 2.0)
                .color(theme.muted_foreground)
                .a11y_hidden(),
        );
    let panel = color_panel(
        look,
        "signature-accent-panel",
        &editor.accent,
        |ui: &mut Ui| &mut self::editor(ui).accent,
        |ui: &mut Ui, hex, _: &mut Tx| set_accent(ui, Some(hex)),
    );
    let sampler = Button::icon_only(
        "signature-accent-pick",
        "Pick accent color from screen",
        &PIPETTE,
    )
    .variant(Variant::Outline)
    .on_press(quiet(pick_from_screen))
    .build(look)
    .help("Pick from screen");
    let trigger = Popover::new("signature-accent", "Pick accent color")
        .align(Align::End)
        .width(Some(256.0))
        .gap(8.0)
        .child(panel)
        .child(sampler)
        .build(
            look,
            trigger,
            editor.accent_open,
            |ui: &mut Ui| &mut self::editor(ui).accent_open,
            layer,
        )
        .w(128.0)
        .justify_between();

    // Reset comes first, so the picker keeps its place whether or not a colour is set.
    let reset = accent.map(|_| {
        Button::icon_only("signature-accent-reset", "Reset accent color", &ROTATE_CCW)
            .disabled(editor.is_saving)
            .on_press(quiet(|ui| {
                self::editor(ui).accent.set(super::PICKER_START);
                set_accent(ui, None);
            }))
            .build(look)
            .help("Use default color")
    });
    row()
        .items_center()
        .justify_between()
        .gap(12.0)
        .min_w(0.0)
        .role("group")
        .label("Accent color")
        .child(caption(look, "Accent color"))
        .child(row().items_center().gap(6.0).children(reset).child(trigger))
}

fn pick_from_screen(ui: &mut Ui) {
    let ticket = super::ticket(ui);
    let post = ui.poster(MAIN);
    sample_color(move |picked| {
        let Some([red, green, blue]) = picked else {
            return;
        };
        post(Box::new(move |ui, _| {
            let hex = format!("#{red:02x}{green:02x}{blue:02x}");
            if let Some(editor) = super::of_ticket(ui, ticket) {
                editor.accent.set(&hex);
                set_accent(ui, Some(hex));
            }
        }));
    });
}

// ---------------------------------------------------------------- Details

fn details(look: Look, editor: &Editor, account: &Account) -> El {
    let draft = &editor.draft;
    let disabled = editor.is_saving;
    let row_of = |key, label, placeholder, max| TextRow {
        key,
        label,
        placeholder,
        max,
        invalid: false,
        disabled,
    };
    let half = |field: El| field.grow(1.0).flex_basis(0.0);
    let placeholder = account.display_name.as_deref().unwrap_or("Your name");
    let name = labelled(
        look,
        row_of(
            "signature-name",
            "Name",
            placeholder,
            MAX_SIGNATURE_NAME_LENGTH,
        ),
        &draft.name,
        |draft| Some(&mut draft.name),
    );
    let role = labelled(
        look,
        row_of(
            "signature-role",
            "Role",
            "Founder",
            MAX_SIGNATURE_ROLE_LENGTH,
        ),
        &draft.role,
        |draft| Some(&mut draft.role),
    );
    let company = labelled(
        look,
        row_of(
            "signature-company",
            "Company",
            "Acme Inc.",
            MAX_SIGNATURE_COMPANY_LENGTH,
        ),
        &draft.company,
        |draft| Some(&mut draft.company),
    );
    let website = labelled(
        look,
        TextRow {
            invalid: is_bad_link(&draft.company_url.text),
            ..row_of(
                "signature-company-url",
                "Company website",
                "https://example.com",
                MAX_SIGNATURE_URL_LENGTH,
            )
        },
        &draft.company_url,
        |draft| Some(&mut draft.company_url),
    );
    let pair = |left: El, right: El| {
        row()
            .items_start()
            .gap(12.0)
            .child(half(left))
            .child(half(right))
    };
    col()
        .items_stretch()
        .gap(12.0)
        .child(pair(name, role))
        .child(pair(company, website))
}
