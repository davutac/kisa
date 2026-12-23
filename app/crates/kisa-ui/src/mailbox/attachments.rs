//! The attachments of a row: a press previews one, or saves it if it has no preview.

use crate::rows::parts;
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{
    AttachmentId, AttachmentRequest, AttachmentSummary, ThreadKey, ThreadSummary, UserError,
};
use kisa_kit::icons::lucide::{DOWNLOAD, EYE};
use kisa_kit::paint::radius;
use kisa_kit::spinner::spinner;
use kisa_kit::{Look, icons};
use kisa_shared::attachment::{attachment_preview_kind, attachment_type_label};
use rune::{El, Tx, el};

/// The attachment being opened, and the row whose others wait for it.
#[derive(PartialEq)]
pub(super) struct Opening {
    row: ThreadKey,
    index: usize,
}

/// Which attachment of this row is being opened.
pub(super) fn opening(ui: &Ui, row: &ThreadKey) -> Option<usize> {
    let opening = ui.main().mailbox.opening.as_ref();
    let opening = opening.filter(|opening| opening.row == *row);
    opening.map(|opening| opening.index)
}

pub(super) fn line(ui: &Ui, look: Look, thread: &ThreadSummary, row_key: &str) -> Option<El> {
    let key = thread.key();
    let opening = opening(ui, &key);
    parts::attachments(look, &thread.attachments, |index, attachment| {
        pill(look, &key, row_key, index, attachment, opening)
    })
}

fn pill(
    look: Look,
    thread: &ThreadKey,
    row_key: &str,
    index: usize,
    attachment: &AttachmentSummary,
    opening: Option<usize>,
) -> El {
    let theme = look.theme;
    let kind = attachment_type_label(&attachment.filename, &attachment.media_type);
    let previews = attachment_preview_kind(&attachment.filename, &attachment.media_type).is_some();
    let verb = if previews { "Preview" } else { "Download" };
    let title = format!("{verb} {} ({kind})", attachment.filename);
    let art = if opening == Some(index) {
        spinner(look, 12.0)
    } else {
        icons::stroke(if previews { &EYE } else { &DOWNLOAD }, 12.0, 2.0)
    };
    let is_disabled = attachment.attachment_id.is_none() || opening.is_some();
    let curve = look.motion.css_transition(kisa_kit::motion::secs::DEFAULT);
    let face = parts::file_frame(look)
        .key(format!("{row_key}-file-{index}"))
        .pl(7.0)
        .pr(9.0)
        .hover_group_pointer()
        .no_window_drag()
        // Inside the border only: that lets the row's shade through.
        .child(
            el().pin(Some(1.0), Some(1.0), Some(1.0), Some(1.0))
                .radius(radius::SM - 1.0)
                .fill(theme.card)
                .group_fill(theme.muted)
                .group_motion(curve, curve)
                .inert(),
        )
        .children(parts::file_words(look, art, &attachment.filename, &kind));
    let face = kisa_kit::ui::surface::dimmed(look, face, is_disabled);
    let mut button = rune_headless::Button::new(face)
        .label(title.clone())
        .disabled(is_disabled);
    if let Some(attachment_id) = attachment.attachment_id.clone() {
        let request = request(thread, attachment, attachment_id);
        let opening = (thread.clone(), index);
        button = button.on_press(move |ui: &mut Ui, tx: &mut Tx| {
            open(ui, opening.clone(), request.clone(), previews, tx);
        });
    }
    button.build().tab_index(-1).help(title)
}

fn request(
    thread: &ThreadKey,
    attachment: &AttachmentSummary,
    attachment_id: AttachmentId,
) -> AttachmentRequest {
    AttachmentRequest {
        account_id: thread.account_id.clone(),
        attachment_id,
        message_id: attachment.message_id.clone(),
        part_id: attachment.part_id.clone(),
    }
}

fn open(
    ui: &mut Ui,
    (row, index): (ThreadKey, usize),
    request: AttachmentRequest,
    previews: bool,
    _tx: &mut Tx,
) {
    ui.main_mut().mailbox.opening = Some(Opening {
        row: row.clone(),
        index,
    });
    let this = Opening { row, index };
    if previews {
        ui.ask(
            MAIN,
            |service, done| service.open_attachment_preview(request, done),
            move |ui, reply, tx| opened(ui, &this, reply.err(), tx),
        );
    } else {
        ui.ask(
            MAIN,
            move |service, done| service.save_attachment(MAIN, request, done),
            move |ui, reply, tx| opened(ui, &this, reply.err(), tx),
        );
    }
}

fn opened(ui: &mut Ui, this: &Opening, error: Option<UserError>, tx: &mut Tx) {
    let opening = &mut ui.main_mut().mailbox.opening;
    if opening.as_ref() == Some(this) {
        *opening = None;
    }
    if let Some(error) = error {
        ui.show_error(MAIN, error.message(), tx);
    }
}
