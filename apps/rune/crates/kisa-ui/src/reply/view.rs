//! The area under the messages: the form of a reply or a forward, or what stands for a draft while the
//! form is closed.

use super::{create_view, send};
use crate::compose::editor::EditorWords;
use crate::compose::letter::{Message, Place, Work};
use crate::compose::{
    actions::{key_shade, send_keys},
    ai_button, clean, drop, fields, form,
};
use crate::hotkeys::{self, Command};
use crate::reader::address;
use crate::reader::attachments::attachments;
use crate::reader::forwarded_message;
use crate::scheduled::quiet::{Quiet, quiet_destructive};
use crate::ui::Ui;
use crate::windows::WindowId;
use kisa_contracts::{DraftKind, ReplyAction, ThreadMessage};
use kisa_kit::icons::lucide::{CHEVRON_DOWN, FORWARD, REPLY, REPLY_ALL, SEND, TRASH_2};
use kisa_kit::paint::radius;
use kisa_kit::spinner::spinner;
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::button_group::ButtonGroup;
use kisa_kit::{Look, font};
use rune::{Cx, El, Tx, col, el, row, text};

const AREA: &str = "reply";
/// What stays at the top of a conversation, with some room under it.
const STUCK: f32 = 80.0;

/// Whether this shows depends on the draft; that it is there reads the draft.
pub(super) fn view(ui: &Ui, win: WindowId, look: Look, cx: &mut Cx<Ui>, layer: &mut Vec<El>) -> El {
    let Some(reader) = ui.reader(win) else {
        return el();
    };
    let key = reader.key();
    let place = col()
        .key(format!("reply-of-{}-{}", key.account_id, key.thread_id))
        .items_stretch()
        .on_mount(move |ui: &mut Ui, _: &mut Tx| super::opened(ui, win));
    if !super::session::has_draft(ui, win) {
        return place;
    }
    let state = &reader.reply;
    let messages = reader.thread().map(|thread| thread.messages.as_slice());
    let target = messages
        .unwrap_or_default()
        .iter()
        .find(|message| Some(&message.id) == state.letter.message_id());
    place.child(match target {
        Some(message) if state.is_open => area(ui, win, look, cx, message, layer),
        target => closed(ui, win, look, target),
    })
}

fn area(
    ui: &Ui,
    win: WindowId,
    look: Look,
    cx: &mut Cx<Ui>,
    message: &ThreadMessage,
    layer: &mut Vec<El>,
) -> El {
    let theme = look.theme;
    let place = Place::Reply(win);
    let is_forward = ui.reader(win).is_some_and(|reader| {
        // Fixed for the life of a draft.
        reader.reply.letter.kind() == DraftKind::Forward
    });
    let words = EditorWords {
        label: "Message",
        placeholder: if is_forward {
            "Add a message"
        } else {
            "Write a reply"
        },
    };
    let ai = ai_group(ui, win, look, is_forward, layer);
    let editor = form::message(ui, look, cx, Message::Reply(win), &words, ai, layer);
    let line = |part: El| {
        part.border_sides([0.0, 0.0, 1.0, 0.0], theme.border)
            .border_layout()
    };
    let mut form = col()
        .items_stretch()
        // Nothing in it reaches the corners. A rounded clip would hide the web views in it: see
        // `corners_over`.
        .clip_x()
        .clip_y()
        .child(line(header(ui, win, look, message, is_forward)))
        .child(fields::recipients(ui, look, place, layer))
        .child(line(editor.min_h(192.0)));
    if is_forward {
        form = form
            .child(forwarded_message(ui, win, look, &message.id))
            .children(attachments(ui, win, look, message));
    }
    let area = col()
        .key(AREA)
        .role("region")
        .label(if is_forward {
            "Forward message"
        } else {
            "Reply"
        })
        .items_stretch()
        .mt(12.0)
        .radius(radius::XL)
        .border(1.0, theme.border)
        .padding(1.0)
        .fill(theme.card)
        .child(form.child(footer(ui, win, look)))
        .on_mount(move |_: &mut Ui, tx: &mut Tx| bring_up(win, tx));
    drop::onto_form(ui, look, Message::Reply(win), area)
}

/// Glides the page until the form is under the labels, or the page ends.
fn bring_up(win: WindowId, tx: &mut Tx) {
    tx.read_layout(AREA, move |ui: &mut Ui, area, tx| {
        let (Some([_, top, ..]), Some(reader)) = (area, ui.reader(win)) else {
            return;
        };
        let top = top - reader.viewport[1] - STUCK;
        tx.read_scroll_offset(AREA, move |_: &mut Ui, page, tx| {
            if let Some(page) = page {
                tx.scroll_to(AREA, 0.0, (page.offset[1] + top).max(0.0));
            }
        });
    });
}

/// Whom it answers, and the way to put it away.
fn header(ui: &Ui, win: WindowId, look: Look, message: &ThreadMessage, is_forward: bool) -> El {
    let theme = look.theme;
    let dates = ui.clock.dates();
    let words = |words: String| text(words).font(font::XS).color(theme.muted_foreground);
    let verb = if is_forward {
        "Forwarding message from"
    } else {
        "Replying to"
    };
    let sender = address::parse(&message.from);
    let command = Command::ThreadComposerClose;
    let is_busy = ui
        .reader(win)
        .is_some_and(|reader| reader.reply.letter.is_busy());
    let close = Button::icon_only("reply-close", command.label(), &CHEVRON_DOWN)
        .size(Size::IconSm)
        .ink(theme.muted_foreground)
        .disabled(is_busy)
        .on_press(move |ui: &mut Ui, tx: &mut Tx| {
            super::run(ui, win, Command::ThreadComposerClose, tx);
        })
        .build(look);
    let close = hotkeys::help(ui, close, "Close and keep draft", command, None);
    row()
        .min_h(41.0)
        .min_w(0.0)
        .items_center()
        .gap(6.0)
        .pl(16.0)
        .pr(8.0)
        .py(8.0)
        .child(
            words(format!("{verb} {}", sender.label()))
                .truncate()
                .shrink()
                .min_w(0.0),
        )
        .child(words("·".to_owned()).a11y_hidden())
        .child(
            words(dates.detailed_mail_date(message.sent_at, ui.clock.now()))
                .font(font::tabular(font::XS))
                .help(dates.exact(message.sent_at)),
        )
        .child(el().grow(1.0))
        .child(close)
}

/// Writing a reply and cleaning one up, inside one edge. A forward is only cleaned up.
fn ai_group(ui: &Ui, win: WindowId, look: Look, is_forward: bool, layer: &mut Vec<El>) -> El {
    let message = Message::Reply(win);
    let corner = Size::Default.radius();
    let left = if is_forward { corner } else { 0.0 };
    let clean = ai_button::clean_button(ui, message)
        .variant(Variant::Ghost)
        .corners([left, corner, corner, left])
        .build(look)
        // Its border lies over its neighbour's, as in a group of plain buttons.
        .ml(if is_forward { 0.0 } else { -1.0 });
    let clean = ai_button::clean_tip(ui, look, message, layer, clean);
    let mut group = ButtonGroup::new().name("AI reply actions");
    if clean::can_clean(ui, message) || (!is_forward && super::create::can_create(ui, win)) {
        group = group.ai();
    }
    if !is_forward {
        group = group.child(create_view::button(ui, win, look, layer));
    }
    group.child(clean).build(look)
}

fn footer(ui: &Ui, win: WindowId, look: Look) -> El {
    let letter = ui.reader(win).map(|reader| &reader.reply.letter);
    let is_sending = letter.is_some_and(|letter| letter.work == Some(Work::Sending));
    let is_busy = letter.is_some_and(crate::compose::letter::Letter::is_busy);
    let is_asking = ui
        .reader(win)
        .is_some_and(|reader| reader.reply.create.is_open);
    let can_send = send::can_send(ui, win, false) && !is_asking;
    let command = Command::ThreadComposerSend;
    let variant = if can_send {
        Variant::Default
    } else {
        Variant::Secondary
    };
    let mut button = Button::new("reply-send")
        .variant(variant)
        .size(Size::Lg)
        .corners([16.0; 4])
        .label(if is_sending { "Sending…" } else { "Send" })
        .disabled(!can_send)
        .on_press(move |ui: &mut Ui, tx: &mut Tx| send::send(ui, win, tx));
    button = if is_sending {
        button.start(spinner(look, 16.0).color(look.theme.secondary_foreground))
    } else {
        button.icon(&SEND)
    };
    row()
        .items_center()
        .justify_between()
        .gap(8.0)
        .padding(8.0)
        .child(discard(
            ui,
            win,
            look,
            Command::ThreadComposerDiscard,
            is_busy,
        ))
        .child(
            button
                .end(send_keys(ui, look, command).fill(key_shade(look, can_send)))
                .build(look),
        )
}

fn discard(ui: &Ui, win: WindowId, look: Look, command: Command, is_disabled: bool) -> El {
    let button = quiet_destructive(
        look,
        "reply-discard".to_owned(),
        "Discard draft".to_owned(),
        &TRASH_2,
        &Quiet {
            ink: look.theme.muted_foreground,
            icon: 16.0,
            edge: 0.0,
            radius: radius::MD,
        },
    )
    .disabled(is_disabled)
    .on_press(move |ui: &mut Ui, _: &mut Tx| super::discard(ui, win))
    .build(look)
    .size(32.0, 32.0);
    hotkeys::help(ui, button, command.label(), command, None)
}

/// A draft that is kept: go on with it, or throw it away. Its message may have gone.
fn closed(ui: &Ui, win: WindowId, look: Look, target: Option<&ThreadMessage>) -> El {
    let theme = look.theme;
    let letter = ui.reader(win).map(|reader| &reader.reply.letter);
    let is_busy = letter.is_some_and(crate::compose::letter::Letter::is_busy);
    let kind = letter.map_or(DraftKind::Reply, |letter| letter.kind());
    let (command, action, art, label) = match kind {
        DraftKind::Forward => (
            Command::ThreadForwardMessage,
            ReplyAction::Forward,
            &FORWARD,
            "Continue forwarding",
        ),
        DraftKind::ReplyAll => (
            Command::ThreadReplyAllToMessage,
            ReplyAction::ReplyAll,
            &REPLY_ALL,
            "Continue reply all",
        ),
        DraftKind::Reply | DraftKind::New => (
            Command::ThreadReplyToMessage,
            ReplyAction::Reply,
            &REPLY,
            "Continue reply",
        ),
    };
    let rest = if let Some(message) = target {
        let id = message.id.clone();
        let button = Button::new("reply-continue")
            .variant(Variant::Secondary)
            .size(Size::Lg)
            .corners([16.0; 4])
            .icon(art)
            .label(label)
            .end(send_keys(ui, look, command))
            .disabled(is_busy)
            .on_press(move |ui: &mut Ui, tx: &mut Tx| {
                super::start(ui, win, id.clone(), action, tx);
            })
            .build(look);
        hotkeys::help(ui, button, command.label(), command, None)
    } else {
        row()
            .min_h(48.0)
            .min_w(0.0)
            .grow(1.0)
            .shrink()
            .items_center()
            .px(16.0)
            .child(
                text("The original message for this draft is unavailable.")
                    .font(font::SM)
                    .color(theme.muted_foreground)
                    .wrap()
                    .shrink()
                    .min_w(0.0),
            )
    };
    row()
        .key("saved-draft")
        .role("region")
        .label("Saved draft")
        .mt(12.0)
        .items_center()
        .justify_between()
        .gap(8.0)
        .padding(9.0)
        .radius(radius::XL)
        .border(1.0, theme.border)
        .fill(theme.card)
        .child(discard(ui, win, look, Command::ThreadDiscardDraft, is_busy))
        .child(rest)
}
