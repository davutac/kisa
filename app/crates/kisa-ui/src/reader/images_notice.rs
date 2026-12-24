//! What stands over a message whose images were not loaded, with the two ways to consent: once, for
//! this message, or for good, for this sender. The second is offered only where the sender's address
//! can be believed.

use super::address;
use super::bodies;
use crate::data::trusted_senders;
use crate::ui::Ui;
use crate::windows::WindowId;
use kisa_contracts::{ThreadMessage, TrustedImageSender};
use kisa_kit::icons::lucide::IMAGE_OFF;
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::{Look, font};
use kisa_shared::sender_trust::can_apply_sender_trust;
use rune::{El, Tx, icon, row, text};

pub fn images_notice(win: WindowId, look: Look, message: &ThreadMessage) -> El {
    let theme = look.theme;
    let id = message.id.clone();
    let once = link(format!("show-images-{id}"), "Show images below")
        .on_press(move |ui: &mut Ui, tx: &mut Tx| bodies::show_images(ui, win, &id, tx))
        .build(look);

    let always = can_apply_sender_trust(message).then(|| {
        let id = message.id.clone();
        let sender_email = address::parse(&message.from).email.to_owned();
        let label = format!("Always display images from {sender_email}");
        let button = link(format!("always-show-images-{id}"), &label)
            .truncate()
            .on_press(move |ui: &mut Ui, tx: &mut Tx| {
                let Some(reader) = ui.reader(win) else {
                    return;
                };
                let sender = TrustedImageSender {
                    account_id: reader.key().account_id.clone(),
                    sender_email: sender_email.clone(),
                };
                trusted_senders::trust(ui, win, sender);
                bodies::show_images(ui, win, &id, tx);
            })
            .build(look);
        let dot = text("·")
            .font(font::XS)
            .color(theme.muted_foreground)
            .a11y_hidden();
        [dot, button.shrink().min_w(0.0)]
    });

    row()
        .key("images-notice")
        .w_full()
        .min_w(0.0)
        .flex_wrap()
        .items_center()
        .gaps(2.0, 6.0)
        .px(16.0)
        .pt(4.0)
        .pb(8.0)
        .child(icon(&IMAGE_OFF, 14.0).color(theme.muted_foreground))
        .child(
            text("Images are not displayed.")
                .font(font::medium(font::XS))
                .color(theme.foreground),
        )
        .child(once)
        .children(always.into_iter().flatten())
}

fn link(key: String, label: &str) -> Button {
    Button::new(key)
        .variant(Variant::Link)
        .size(Size::Xs)
        .font(font::medium(font::XS_RELAXED))
        .height(19.5)
        .px(0.0)
        .label(label)
}
