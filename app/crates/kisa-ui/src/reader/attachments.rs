//! The files of a message. What can be shown opens in a window of its own; the rest is saved where the
//! user says.

use crate::ui::Ui;
use crate::windows::WindowId;
use kisa_contracts::{AttachmentRequest, AttachmentSummary, MessageId, ThreadMessage};
use kisa_kit::icons::lucide::{DOWNLOAD, EYE};
use kisa_kit::motion::secs;
use kisa_kit::paint::radius;
use kisa_kit::spinner::spinner;
use kisa_kit::theme::pct;
use kisa_kit::{Look, font};
use kisa_shared::attachment::{attachment_preview_kind, attachment_type_label};
use rune::{El, Tx, el, icon, row, text};

/// One file, by its message and its place in it.
pub type Opening = (MessageId, usize);

pub fn attachments(ui: &Ui, win: WindowId, look: Look, message: &ThreadMessage) -> Option<El> {
    if message.attachments.is_empty() {
        return None;
    }
    let opening = ui.reader(win).and_then(|reader| reader.attachment.as_ref());
    let pills = message.attachments.iter().enumerate().map(|(at, file)| {
        let is_opening = opening.is_some_and(|(id, index)| *id == message.id && *index == at);
        pill(win, look, message, at, file, is_opening, opening.is_some())
    });
    Some(
        row()
            .key("attachments")
            .w_full()
            .min_w(0.0)
            .flex_wrap()
            .gap(6.0)
            .padding(16.0)
            .fill(look.theme.card)
            .role("region")
            .label("Attachments")
            .children(pills),
    )
}

fn pill(
    win: WindowId,
    look: Look,
    message: &ThreadMessage,
    at: usize,
    file: &AttachmentSummary,
    is_opening: bool,
    is_any_opening: bool,
) -> El {
    let theme = look.theme;
    let curve = look.motion.css_transition(secs::DEFAULT);
    let ink = pct(theme.foreground, 0.8);
    let kind = attachment_type_label(&file.filename, &file.media_type);
    let is_shown = attachment_preview_kind(&file.filename, &file.media_type).is_some();
    let (verb, art) = if is_shown {
        ("Preview", &EYE)
    } else {
        ("Download", &DOWNLOAD)
    };
    let name = format!("{verb} {} ({kind})", file.filename);
    let is_disabled = is_any_opening || file.attachment_id.is_none();
    let mark = if is_opening {
        spinner(look, 12.0).color(ink)
    } else {
        icon(art, 12.0).color(ink)
    };
    let face = row()
        .key(format!("attachment-{}-{at}", message.id))
        .h(24.0)
        .max_w(256.0)
        .min_w(0.0)
        .items_center()
        .gap(6.0)
        .px(7.0)
        .radius(radius::SM)
        .fill(theme.card)
        .hover_fill(theme.muted)
        .hover_motion(curve, curve)
        .border(1.0, theme.border)
        .opacity(if is_disabled { 0.5 } else { 1.0 })
        .child(mark)
        .child(
            text(file.filename.as_str())
                .font(font::medium(font::XS))
                .color(ink)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
        .child(
            row()
                .items_center()
                .gap(6.0)
                .a11y_hidden()
                .child(el().size(1.0, 13.33).fill(theme.border))
                .child(
                    text(kind)
                        .font(font::wide(font::semibold(font::px(10.0, 13.33))))
                        .color(theme.muted_foreground),
                ),
        )
        .help(name.clone());
    let file = file.clone();
    let id = message.id.clone();
    rune_headless::Button::new(face)
        .label(name)
        .disabled(is_disabled)
        .on_press(move |ui: &mut Ui, _: &mut Tx| {
            open(ui, win, (id.clone(), at), &file, is_shown);
        })
        .build()
}

fn open(ui: &mut Ui, win: WindowId, opening: Opening, file: &AttachmentSummary, is_shown: bool) {
    let reader = ui.reader_mut(win);
    let Some(attachment_id) = file.attachment_id.clone() else {
        return;
    };
    if reader.attachment.is_some() {
        return;
    }
    let request = AttachmentRequest {
        account_id: reader.key.account_id.clone(),
        attachment_id,
        message_id: opening.0.clone(),
        part_id: file.part_id.clone(),
    };
    let number = reader.opening;
    reader.attachment = Some(opening);
    let done = move |ui: &mut Ui, error: Option<String>, tx: &mut Tx| {
        // The reader may show another conversation by now, but the user still asked for the file.
        let reader = ui.reader_mut(win);
        if reader.opening == number {
            reader.attachment = None;
        }
        if let Some(error) = error {
            ui.show_error(win, &error, tx);
        }
    };
    if is_shown {
        ui.ask(
            win,
            |service, answer| service.open_attachment_preview(request, answer),
            move |ui, reply, tx| done(ui, reply.err().map(|e| e.message().to_owned()), tx),
        );
    } else {
        ui.ask(
            win,
            |service, answer| service.save_attachment(win, request, answer),
            move |ui, reply, tx| done(ui, reply.err().map(|e| e.message().to_owned()), tx),
        );
    }
}
