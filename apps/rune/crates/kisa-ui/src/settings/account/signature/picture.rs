//! The image of a signature: choosing it, its shape, size and link.

use super::controls::{Choice, TextRow, caption, labelled, segments, words};
use super::draft::{Picture, Shown, is_bad_link};
use super::{Editor, edit, editor, of_ticket, preview, ticket};
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{
    MAX_SIGNATURE_URL_LENGTH, SignatureImageFrame, SignatureImageSize, SignatureImageSource,
    SignatureLayout, SignatureVariant, UserFile,
};
use kisa_html::to_image_data_url;
use kisa_kit::icons::lucide::{IMAGE_PLUS, TRASH_2};
use kisa_kit::icons::stroke;
use kisa_kit::paint::radius;
use kisa_kit::spinner::spinner;
use kisa_kit::theme::pct;
use kisa_kit::ui::button::{Button, Variant};
use kisa_kit::{Look, font};
use rune::{El, FileDialogOptions, SurfaceFit, TextEdit, Tx, col, row, text};
use std::path::PathBuf;
use std::sync::Arc;

const EXTENSIONS: [&str; 6] = ["png", "jpg", "jpeg", "webp", "gif", "svg"];

fn shown(ui: &Ui, bytes: Arc<[u8]>, media_type: &str) -> Option<Shown> {
    Some(Shown {
        data_url: to_image_data_url(media_type, &bytes)?,
        image: ui.images.load(bytes),
    })
}

/// Fetches the stored image of the signature just put into the editor. Without it the preview has a
/// gap where it goes, which is nothing to interrupt anyone for.
pub(super) fn load(ui: &mut Ui) {
    let editor = editor(ui);
    let Some(source) = editor.draft.picture.as_ref().map(|picture| &picture.source) else {
        return;
    };
    let (account_id, asset_id) = match source {
        SignatureImageSource::Existing { asset_id } => {
            let Some(account_id) = editor.account_id.clone() else {
                return;
            };
            (account_id, asset_id.clone())
        }
        SignatureImageSource::Copy {
            asset_id,
            source_account_id,
        } => (source_account_id.clone(), asset_id.clone()),
        SignatureImageSource::Staged { .. } => return,
    };
    let source = source.clone();
    let ticket = ticket(ui);
    ui.ask(
        MAIN,
        |service, done| {
            service.load_signature_image_preview(
                account_id,
                asset_id,
                SignatureVariant::Source,
                done,
            );
        },
        move |ui, reply, _| {
            let Ok(loaded) = reply else { return };
            let shown = shown(ui, loaded.bytes, &loaded.media_type);
            let picture = of_ticket(ui, ticket)
                .and_then(|editor| editor.draft.picture.as_mut())
                .filter(|picture| picture.source == source);
            if let Some(picture) = picture {
                picture.natural = (loaded.width.get(), loaded.height.get());
                picture.shown = shown;
                preview::refresh(ui);
            }
        },
    );
}

fn choose(_: &mut Ui, tx: &mut Tx) {
    let options = FileDialogOptions::new().filter("Images", &EXTENSIONS);
    tx.open_file(options, |ui: &mut Ui, answer, tx| match answer {
        Ok(Some(path)) => stage(ui, path, tx),
        Ok(None) => {}
        Err(_) => ui.show_error(MAIN, "Could not load the selected image", tx),
    });
}

/// Hands the file to the engine, which keeps it until the signature is saved.
fn stage(ui: &mut Ui, path: PathBuf, tx: &mut Tx) {
    if !editor(ui).is_open || editor(ui).is_saving {
        return;
    }
    let Ok(file) = UserFile::from_a_file_the_user_picked_dropped_or_pasted(path, "") else {
        ui.show_error(MAIN, "Could not load the selected image", tx);
        return;
    };
    editor(ui).is_staging = true;
    let ticket = ticket(ui);
    ui.ask(
        MAIN,
        |service, done| service.stage_signature_image(MAIN, file, done),
        move |ui, reply, tx| {
            let Some(editor) = of_ticket(ui, ticket) else {
                return;
            };
            editor.is_staging = false;
            let staged = match reply {
                Ok(staged) => staged,
                Err(error) => {
                    ui.show_error(MAIN, error.message(), tx);
                    return;
                }
            };
            let shown = shown(ui, staged.preview_bytes, &staged.media_type);
            edit(ui, |draft| {
                let before = draft.picture.take();
                let natural = (staged.natural_width.get(), staged.natural_height.get());
                let source = SignatureImageSource::Staged {
                    stage_id: staged.stage_id,
                };
                draft.picture = Some(match before {
                    Some(before) => Picture {
                        natural,
                        shown,
                        source,
                        ..before
                    },
                    None => Picture {
                        alt: draft.name.text.clone(),
                        frame: SignatureImageFrame::Circle,
                        size: SignatureImageSize::Md,
                        href: TextEdit::new(""),
                        natural,
                        shown,
                        source,
                    },
                });
            });
        },
    );
}

pub(super) fn form(look: Look, editor: &Editor) -> El {
    let theme = look.theme;
    let picture = editor.draft.picture.as_ref();
    let is_minimal = editor.draft.layout == SignatureLayout::Minimal;
    let disabled = editor.is_saving || editor.is_staging;
    let (title, about, action) = match picture {
        Some(_) => (
            "Signature image",
            "Embedded in each email you send.",
            "Replace",
        ),
        None => (
            "Avatar or logo",
            "PNG, JPEG, WebP, GIF or SVG, embedded in each email.",
            "Choose image",
        ),
    };
    let about = if is_minimal {
        "The Minimal layout doesn't show an image."
    } else {
        about
    };
    let remove = picture.map(|_| {
        Button::icon_only("signature-image-remove", "Remove signature image", &TRASH_2)
            .disabled(disabled)
            .on_press(|ui: &mut Ui, _: &mut Tx| edit(ui, |draft| draft.picture = None))
            .build(look)
            .help("Remove image")
    });
    let card = row()
        .items_center()
        .gap(12.0)
        .padding(11.0)
        .radius(radius::LG)
        .fill(pct(theme.muted, 0.4))
        .border(1.0, theme.border)
        .child(thumbnail(look, editor))
        .child(
            col()
                .items_stretch()
                .grow(1.0)
                .flex_basis(0.0)
                .min_w(0.0)
                .child(
                    text(title)
                        .font(font::medium(font::XS))
                        .color(theme.popover_foreground),
                )
                .child(
                    text(about)
                        .font(font::XS)
                        .color(theme.muted_foreground)
                        .wrap(),
                ),
        )
        .child(
            row()
                .items_center()
                .gap(6.0)
                .child(
                    Button::new("signature-image-choose")
                        .label(action)
                        .variant(Variant::Secondary)
                        .disabled(disabled)
                        .on_press(choose)
                        .build(look),
                )
                .children(remove),
        );
    let form = col().items_stretch().gap(12.0).child(card);
    match picture {
        Some(picture) if !is_minimal => form.children(options(look, picture, editor.is_saving)),
        _ => form,
    }
}

fn thumbnail(look: Look, editor: &Editor) -> El {
    let theme = look.theme;
    let picture = editor.draft.picture.as_ref();
    let frame = picture.map_or(SignatureImageFrame::Circle, |picture| picture.frame);
    let corner = match frame {
        SignatureImageFrame::Circle => 20.0,
        SignatureImageFrame::Rounded => radius::LG,
        SignatureImageFrame::Logo => radius::MD,
    };
    let is_logo = frame == SignatureImageFrame::Logo;
    let boxed = row()
        .w(40.0)
        .h(40.0)
        .center()
        .radius(corner)
        .fill(theme.background)
        .border(1.0, theme.border)
        .a11y_hidden();
    if editor.is_staging {
        return boxed.child(spinner(look, 16.0).color(theme.muted_foreground));
    }
    let Some(shown) = picture.and_then(|picture| picture.shown.as_ref()) else {
        return boxed.child(stroke(&IMAGE_PLUS, 16.0, 2.0).color(theme.muted_foreground));
    };
    let (side, fit) = if is_logo {
        (30.0, SurfaceFit::Fit)
    } else {
        (38.0, SurfaceFit::Fill)
    };
    boxed.child(
        rune::el()
            .w(side)
            .h(side)
            .radius(if is_logo { 0.0 } else { corner - 1.0 })
            .pixels_fit(shown.image.pixels(), fit),
    )
}

fn change(ui: &mut Ui, change: impl FnOnce(&mut Picture)) {
    edit(ui, |draft| {
        if let Some(picture) = &mut draft.picture {
            change(picture);
        }
    });
}

fn options(look: Look, picture: &Picture, disabled: bool) -> [El; 2] {
    let choice = |label: &str, choices: El| {
        col()
            .items_start()
            .gap(6.0)
            .child(caption(look, label))
            .child(choices)
    };
    let shapes = segments(
        look,
        "Image style",
        picture.frame,
        disabled,
        vec![
            Choice::new(SignatureImageFrame::Circle, "Circle"),
            Choice::new(SignatureImageFrame::Rounded, "Rounded"),
            Choice::new(SignatureImageFrame::Logo, "Logo"),
        ],
        |ui, frame| change(ui, |picture| picture.frame = frame),
    );
    let sizes = segments(
        look,
        "Image size",
        picture.size,
        disabled,
        vec![
            Choice::new(SignatureImageSize::Sm, "Small image").face(words("S")),
            Choice::new(SignatureImageSize::Md, "Medium image").face(words("M")),
            Choice::new(SignatureImageSize::Lg, "Large image").face(words("L")),
        ],
        |ui, size| change(ui, |picture| picture.size = size),
    );
    let link = labelled(
        look,
        TextRow {
            key: "signature-image-link",
            label: "Image link",
            placeholder: "https://example.com",
            max: MAX_SIGNATURE_URL_LENGTH,
            invalid: is_bad_link(&picture.href.text),
            disabled,
        },
        &picture.href,
        |draft| draft.picture.as_mut().map(|picture| &mut picture.href),
    );
    [
        row()
            .flex_wrap()
            .gaps(12.0, 24.0)
            .child(choice("Shape", shapes))
            .child(choice("Size", sizes)),
        link,
    ]
}
