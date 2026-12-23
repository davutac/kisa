//! The signature under a text, as the message will carry it. It is not part of the text: it can only
//! be taken out of this one message, and put back.
//!
//! The view shows a cleaned document that reaches no network, and nothing in it can be pressed.

use super::letter::{Message, Place, letter, letter_for, letter_mut};
use crate::ui::Ui;
use kisa_contracts::{SignatureAssetId, SignatureSnapshot, SignatureVariant};
use kisa_html::{ColorScheme, MessageDocument, to_image_data_url};
use kisa_kit::icons::lucide::{PLUS, X};
use kisa_kit::motion::secs;
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::{Look, font};
use kisa_shared::signature::{replace_signature_image_source, signature_snapshot};
use kisa_webview::{Appearance, Document, Event, Images, MIN_HEIGHT, MessageView, Script};
use rune::{El, Tx, col, el, row};

/// About as wide as the text. The view measures itself again once it is on screen.
const WIDTH: f32 = 568.0;

/// What shows the signature of one letter.
#[derive(Default)]
pub(crate) struct SignatureView {
    view: Option<MessageView>,
    height: f32,
    /// The signature's picture as a `data:` address, once it was read. The empty one could not be.
    picture: Option<(SignatureAssetId, String)>,
}

/// The block, or the button that puts a signature back. `None`: the account has none.
pub(super) fn block(ui: &Ui, look: Look, message: Message) -> Option<El> {
    let place = Place::from(message);
    let letter = letter(ui, place)?;
    let is_disabled = letter.is_locked();
    let Some(signature) = &letter.signature else {
        return signature_of_account(ui, message).map(|_| add(look, message, is_disabled));
    };
    let theme = look.theme;
    let shown = match &letter.signature_view.view {
        Some(view) => {
            view.set_zoom(ui.prefs.zoom());
            view.set_backdrop(theme.card);
            view.element(letter.signature_view.height.max(MIN_HEIGHT))
        }
        None => el().h(MIN_HEIGHT),
    };
    let is_dark = theme.dark;
    // Another signature, letter or theme is another document, which is loaded as this mounts.
    let of = format!("{}-{}-{is_dark}", letter.stamp(), signature.account_id);
    let shown = col()
        .key(format!("signature-{of}"))
        .items_stretch()
        .role("document")
        .label("Draft email signature")
        .on_mount(move |ui: &mut Ui, _| show(ui, message, is_dark))
        .child(shown);
    let curve = look.motion.css_transition(secs::DEFAULT);
    let name = "Remove signature from this email";
    let remove = Button::icon_only(place.key("signature-remove"), name, &X)
        .icon_size(14.0)
        .height(24.0)
        .ink(theme.muted_foreground)
        .disabled(is_disabled)
        .on_press(move |ui: &mut Ui, tx: &mut Tx| remove(ui, message, tx))
        .build(look)
        .w(24.0)
        .help(name);
    let remove = el()
        .pin(None, Some(6.0), Some(8.0), None)
        .group_opacity(0.0, 1.0)
        .group_focus_within(place.key("signature"))
        .group_motion(curve, curve)
        .child(remove);
    Some(
        col()
            .key(place.key("signature"))
            .role("region")
            .label("Email signature")
            .hover_group()
            .items_stretch()
            .px(16.0)
            .py(10.0)
            .child(shown)
            .child(remove),
    )
}

fn add(look: Look, message: Message, is_disabled: bool) -> El {
    let button = Button::new(Place::from(message).key("signature-add"))
        .label("Add signature")
        .icon(&PLUS)
        .variant(Variant::Ghost)
        .size(Size::Sm)
        .px(6.0)
        .font(font::medium(font::XS))
        .ink(look.theme.muted_foreground)
        .disabled(is_disabled)
        .on_press(move |ui: &mut Ui, tx: &mut Tx| restore(ui, message, tx))
        .build(look);
    row().items_center().px(16.0).py(6.0).child(button)
}

/// Also the signature of an account whose settings leave it out of replies.
fn signature_of_account(ui: &Ui, message: Message) -> Option<SignatureSnapshot> {
    let letter = letter(ui, message.into())?;
    let account_id = letter.account_id.as_ref()?;
    let settings = ui.data.account_settings.of(account_id);
    signature_snapshot(account_id, &settings.email_signature)
}

pub(super) fn remove(ui: &mut Ui, message: Message, tx: &mut Tx) {
    let letter = letter_mut(ui, message.into());
    letter.signature = None;
    letter.signature_removed = true;
    super::edited(ui, message, tx);
}

fn restore(ui: &mut Ui, message: Message, tx: &mut Tx) {
    let signature = signature_of_account(ui, message);
    let letter = letter_mut(ui, message.into());
    letter.signature = signature;
    letter.signature_removed = false;
    super::edited(ui, message, tx);
}

/// Loads the letter's signature into its view, with the picture once that is here.
fn show(ui: &mut Ui, message: Message, is_dark: bool) {
    let place = Place::from(message);
    let post = ui.poster(place.win());
    let letter = letter_mut(ui, place);
    let stamp = letter.stamp();
    let Some(signature) = &letter.signature else {
        return;
    };
    let shown = &mut letter.signature_view;
    let picture = shown.picture.as_ref();
    let picture = picture.filter(|(id, _)| Some(id) == signature.image_asset_id.as_ref());
    let html = match (&signature.image_content_id, picture) {
        (Some(content_id), Some((_, source))) => {
            replace_signature_image_source(&signature.html, content_id, source)
        }
        _ => signature.html.as_str().into(),
    };
    let (surface, appearance) = if is_dark {
        (ColorScheme::Dark, Appearance::Dark)
    } else {
        (ColorScheme::Light, Appearance::Light)
    };
    let view = shown.view.get_or_insert_with(|| {
        MessageView::new(WIDTH, move |event| {
            // A pressed link leads nowhere here.
            if let Event::HeightChanged { height, .. } = event {
                post(Box::new(move |ui, _| {
                    if let Some(letter) = letter_for(ui, place, stamp) {
                        letter.signature_view.height = height;
                    }
                }));
            }
        })
    });
    view.set_appearance(appearance);
    let document = MessageDocument::signature(&html, surface);
    view.load(document.scripts.into_iter().fold(
        Document::new(document.html, Images::Blocked),
        |document, script| document.script(Script::new(script.name, script.body)),
    ));
    let missing = signature.image_asset_id.clone();
    let account_id = signature.account_id.clone();
    if let Some(asset_id) = missing.filter(|_| picture.is_none()) {
        shown.picture = Some((asset_id.clone(), String::new()));
        let wanted = asset_id.clone();
        let variant = SignatureVariant::Rendered;
        ui.ask(
            place.win(),
            |service, done| {
                service.load_signature_image_preview(account_id, wanted, variant, done);
            },
            move |ui, reply, _| {
                // Without it there is a gap, which is nothing to interrupt anyone for.
                let Some(letter) = letter_for(ui, place, stamp) else {
                    return;
                };
                let Ok(loaded) = reply else { return };
                if let Some(source) = to_image_data_url(&loaded.media_type, &loaded.bytes) {
                    letter.signature_view.picture = Some((asset_id, source));
                    show(ui, message, is_dark);
                }
            },
        );
    }
}
