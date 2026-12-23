//! The attachments of a row: a press previews one, or saves it if it has no preview.

use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{
    AttachmentId, AttachmentRequest, AttachmentSummary, ThreadKey, ThreadSummary, UserError,
};
use kisa_kit::icons::lucide::{DOWNLOAD, EYE};
use kisa_kit::paint::radius;
use kisa_kit::spinner::spinner;
use kisa_kit::theme::pct;
use kisa_kit::ui::badge::count;
use kisa_kit::{Look, font, icons};
use kisa_shared::attachment::{attachment_preview_kind, attachment_type_label};
use rune::{El, Tx, el, row, text};

const SHOWN: usize = 3;

/// The attachment being opened, and the row whose others wait for it.
#[derive(PartialEq)]
pub(super) struct Opening {
    row: ThreadKey,
    index: usize,
}

pub(super) fn line(ui: &Ui, look: Look, thread: &ThreadSummary, row_key: &str) -> Option<El> {
    let attachments = &thread.attachments;
    if attachments.is_empty() {
        return None;
    }
    let key = thread.key();
    let opening = ui
        .main()
        .mailbox
        .opening
        .as_ref()
        .filter(|opening| opening.row == key)
        .map(|opening| opening.index);
    let pills = attachments
        .iter()
        .take(SHOWN)
        .enumerate()
        .map(|(index, attachment)| pill(look, &key, row_key, index, attachment, opening));
    let mut line = row()
        .label("Attachments")
        .role("group")
        .w_full()
        .min_w(0.0)
        .pt(4.0)
        .items_center()
        .gap(6.0)
        .children(pills);
    if let Some(more) = attachments
        .len()
        .checked_sub(SHOWN)
        .filter(|more| *more > 0)
    {
        let plural = if more == 1 { "" } else { "s" };
        let badge = count(look, format!("+{more}"));
        line = line.child(badge.label(format!("{more} more attachment{plural}")));
    }
    Some(line)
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
    let ink = pct(theme.foreground, 0.8);
    let art = if opening == Some(index) {
        spinner(look, 12.0)
    } else {
        icons::stroke(if previews { &EYE } else { &DOWNLOAD }, 12.0, 2.0)
    };
    let is_disabled = attachment.attachment_id.is_none() || opening.is_some();
    let kind = row()
        .h(15.0)
        .items_center()
        .pl(7.0)
        .border_sides([0.0, 0.0, 0.0, 1.0], theme.border)
        .child(
            text(kind)
                .font(font::wide(font::semibold(font::sized(
                    10.0,
                    font::leading::RELAXED,
                ))))
                .color(theme.muted_foreground),
        );
    let curve = look.motion.css_transition(kisa_kit::motion::secs::DEFAULT);
    let face = row()
        .key(format!("{row_key}-file-{index}"))
        .h(24.0)
        .max_w(256.0)
        .shrink()
        .min_w(0.0)
        .pl(7.0)
        .pr(9.0)
        .items_center()
        .gap(6.0)
        .radius(radius::SM)
        .border(1.0, theme.border)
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
        .child(art.color(ink))
        .child(
            text(attachment.filename.clone())
                .font(font::medium(font::XS))
                .color(ink)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
        .child(kind);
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
