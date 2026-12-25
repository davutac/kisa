//! One scheduled email in the list: to whom, when, what, and what is wrong with it.

use super::actions::{self, can_act};
use super::list::Row;
use super::notice::Notice;
use super::quiet::{Quiet, quiet_destructive};
use super::scroll::LIST;
use super::selection::{CANCEL, DISCARD};
use crate::hotkeys::{self, Command};
use crate::mailbox::account_chip;
use crate::rows;
use crate::rows::parts::{self, COLUMN, SLIDE};
use crate::ui::Ui;
use kisa_contracts::{DeliveryState, ScheduledSummary};
use kisa_contracts::{ScheduledAttachment, ScheduledKey};
use kisa_kit::glide::glide_row;
use kisa_kit::icons::lucide::{ARCHIVE_RESTORE, PAPERCLIP, TRASH_2, TRIANGLE_ALERT};
use kisa_kit::island::shown;
use kisa_kit::spinner::spinner;
use kisa_kit::theme::pct;
use kisa_kit::ui::button::{Button, Variant};
use kisa_kit::{Look, font, icons};
use kisa_shared::attachment::attachment_type_label;
use rune::{Color, El, Icon, Tx, col, el, row, text};

/// The line under a row.
const LINE: f32 = 1.0;

/// Names a row on screen.
pub(super) fn row_key(key: &ScheduledKey) -> String {
    format!("scheduled-{}-{}", key.account_id, key.draft_id)
}

pub(super) fn view(ui: &Ui, look: Look, at: &Row) -> El {
    let theme = look.theme;
    let state = &ui.main().scheduled;
    let item = &*at.item;
    let key = row_key(&item.key);
    let is_selected = state.selected.as_ref() == Some(&item.key);
    let is_hovered = state.hovered.as_ref() == Some(&item.key);
    let is_revealed = is_selected || is_hovered;
    let height = at.height - LINE;
    let words = Words::of(ui, item);

    let is_attention = item.delivery_state == DeliveryState::Attention;
    let ground = if is_attention {
        attention_ground(look)
    } else {
        theme.background
    };
    let curve = look.motion.css_transition(kisa_kit::motion::secs::POPUP);
    let shade = |key: &str, share: f32, is_shown: bool| {
        let all = Some(0.0);
        let layer = el().key(key.to_owned()).pin(all, all, all, all);
        shown(layer.fill(pct(theme.foreground, share)), is_shown, curve)
    };
    let mut open = row()
        .w_full()
        .h(height)
        .child(content(ui, look, item, &words));
    if is_selected {
        open = open.child(parts::current_mark(look));
    }
    let mut open = rune_headless::Button::new(open)
        .label(words.spoken.clone())
        .disabled(!can_act(item));
    let opened = item.key.clone();
    open = open.on_press(move |ui: &mut Ui, tx: &mut Tx| {
        tx.focus(LIST, false);
        actions::open(ui, opened.clone(), tx);
    });
    let sheet = el()
        .fill(ground)
        .child(shade("over", 0.04, is_hovered && !is_selected))
        .child(shade("current", 0.07, is_selected))
        .child(open.build().key(format!("{key}-open")).tab_index(-1));
    let buttons = is_revealed.then(|| buttons(ui, look, item, &words, &key, height, is_selected));
    let room = if is_revealed { COLUMN } else { 0.0 };
    let slide = look.motion.motion_tween(SLIDE);
    let hovered = item.key.clone();
    let face = el()
        .w_full()
        .h(height)
        .child(
            state
                .rooms
                .move_to(&key, room)
                .uncover(slide, buttons, sheet),
        )
        .on_hover_change(move |ui: &mut Ui, is_over, tx: &mut Tx| {
            rows::hover(&mut ui.main_mut().scheduled.hovered, &hovered, is_over, tx);
        });
    let line = el()
        .w_full()
        .h(LINE)
        .fill(theme.background)
        .child(el().w_full().h(LINE).fill(pct(theme.border, 0.6)));
    let whole = col().role("row").child(face).child(line);
    glide_row(look, key, at.top, at.height, whole)
}

/// `color-mix(in oklch, var(--card) 95%, var(--destructive))`. The card has no hue of its own, so
/// mixing in Oklab gives the same.
fn attention_ground(look: Look) -> Color {
    let card = look.theme.card.to_oklab();
    let red = look.theme.destructive.to_oklab();
    Color::from_oklab_mapped(std::array::from_fn(|at| {
        card[at] + (red[at] - card[at]) * 0.05
    }))
}

/// What a row says, on screen and to a screen reader.
struct Words {
    subject: String,
    recipients: String,
    date: String,
    exact: String,
    notice: Option<String>,
    spoken: String,
}

impl Words {
    fn of(ui: &Ui, item: &ScheduledSummary) -> Self {
        let dates = ui.clock.dates();
        let now = ui.clock.now();
        let subject = subject_of(item).to_owned();
        let recipients = recipients(&item.recipients);
        let exact = dates.exact(item.scheduled_at);
        let notice = Notice::of(item).map(|notice| notice.text(&dates, now));
        let delivery = match &notice {
            Some(notice) => format!("{notice}, scheduled for {exact}"),
            None => format!("Scheduled for {exact}"),
        };
        let account = &item.key.account_id;
        // A reply is written in its conversation, so opening it here only says so.
        let kind = if item.is_reply {
            "Scheduled reply"
        } else {
            "Edit scheduled email"
        };
        Self {
            spoken: format!("{kind}: {subject}, from {account}, to {recipients}, {delivery}"),
            date: dates.detailed_mail_date(item.scheduled_at, now),
            exact: format!("{exact} ({})", zone_name(ui)),
            subject,
            recipients,
            notice,
        }
    }
}

fn zone_name(ui: &Ui) -> String {
    let dates = ui.clock.dates();
    let zone = dates.time_zone().iana_name();
    zone.unwrap_or("local time").to_owned()
}

pub(super) fn subject_of(item: &ScheduledSummary) -> &str {
    let subject = item.subject.trim();
    if subject.is_empty() {
        "No subject"
    } else {
        subject
    }
}

fn recipients(all: &[String]) -> String {
    match all {
        [] => "No recipient".to_owned(),
        [only] => only.clone(),
        [first, rest @ ..] => format!("{first} +{}", rest.len()),
    }
}

fn content(ui: &Ui, look: Look, item: &ScheduledSummary, words: &Words) -> El {
    let theme = look.theme;
    let line = |words: &str, style, ink| {
        text(words.to_owned())
            .font(style)
            .color(ink)
            .truncate()
            .w_full()
    };
    let mut lines = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .px(16.0)
        .py(12.0)
        .gap(2.0)
        .child(heading(ui, look, item, words))
        .child(line(&words.subject, font::SM, pct(theme.foreground, 0.85)));
    if !item.preview.is_empty() {
        lines = lines.child(line(&item.preview, font::LIST, theme.muted_foreground));
    }
    let attachments = parts::attachments(look, &item.attachments, |_, one| pill(look, one));
    lines = lines.children(attachments);
    if let (Some(kind), Some(words)) = (Notice::of(item), &words.notice) {
        lines = lines.child(notice(look, kind, words));
    }
    lines.h_full()
}

fn heading(ui: &Ui, look: Look, item: &ScheduledSummary, words: &Words) -> El {
    let theme = look.theme;
    let to = row()
        .shrink()
        .min_w(0.0)
        .gap(6.0)
        .child(text("To").font(font::LIST).color(theme.muted_foreground))
        .child(
            text(words.recipients.clone())
                .font(font::medium(font::LIST))
                .color(theme.foreground)
                .truncate()
                .shrink()
                .min_w(0.0)
                .help_when_truncated(words.recipients.as_str()),
        );
    let date = text(words.date.clone())
        .font(font::tabular(font::XS))
        .color(theme.muted_foreground)
        .help(words.exact.clone());
    row()
        .w_full()
        .h(20.0)
        .items_center()
        .gap(8.0)
        .child(to)
        .child(el().grow(1.0).ml(-8.0))
        .child(account_chip(ui, look, &item.key.account_id).max_w_frac(0.35))
        .child(date.ml(4.0))
}

fn pill(look: Look, attachment: &ScheduledAttachment) -> El {
    let kind = attachment_type_label(&attachment.filename, &attachment.media_type);
    let art = icons::stroke(&PAPERCLIP, 12.0, 2.0);
    parts::file_frame(look)
        .px(9.0)
        .fill(look.theme.card)
        .label(format!("{} ({kind})", attachment.filename))
        .children(parts::file_words(look, art, &attachment.filename, &kind))
}

fn notice(look: Look, kind: Notice, words: &str) -> El {
    let theme = look.theme;
    let (art, ink) = match kind {
        Notice::Attention(_) => (
            icons::stroke(&TRIANGLE_ALERT, 14.0, 2.0).color(theme.destructive),
            theme.destructive,
        ),
        Notice::Retrying(_) | Notice::Sending => (spinner(look, 14.0), theme.muted_foreground),
    };
    row()
        .w_full()
        .pt(4.0)
        .items_center()
        .gap(6.0)
        .child(art)
        .child(
            text(words.to_owned())
                .font(font::XS)
                .color(ink)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
}

fn buttons(
    ui: &Ui,
    look: Look,
    item: &ScheduledSummary,
    words: &Words,
    row_key: &str,
    height: f32,
    shows_keys: bool,
) -> El {
    let each = height / 2.0;
    let subject = &words.subject;
    let button = |id: &str, name: String, art: &'static Icon, command: Command| {
        let key = item.key.clone();
        let row_key = format!("{row_key}-{id}");
        let button = if command == Command::ScheduledDiscard {
            let quiet = Quiet {
                ink: look.theme.muted_foreground,
                icon: 16.0,
                edge: 0.0,
                radius: 0.0,
            };
            quiet_destructive(look, row_key, name, art, &quiet)
        } else {
            Button::icon_only(row_key, name, art)
                .variant(Variant::Ghost)
                .ink(look.theme.muted_foreground)
                .icon_size(16.0)
        };
        let button = button
            .corners([0.0; 4])
            .height(each)
            .grow()
            .steady()
            .disabled(!can_act(item))
            .on_press(move |ui: &mut Ui, tx: &mut Tx| {
                // The keyboard stays with the list, not with a button that may go with its row.
                if !tx.by_keys() {
                    tx.focus(LIST, false);
                }
                if command == Command::ScheduledDiscard {
                    actions::ask_to_discard(ui, key.clone());
                } else {
                    actions::cancel(ui, key.clone());
                }
            })
            .build(look)
            .tab_index(-1);
        let label = command.label();
        let button = if shows_keys && can_act(item) {
            hotkeys::help(ui, button, label, command, None)
        } else {
            button.help(label)
        };
        row().w(COLUMN).h(each).child(button)
    };
    let (cancel, discard) = if item.is_reply {
        (
            format!("Cancel reply to {subject} and put it back in its conversation"),
            format!("Discard scheduled reply: {subject}"),
        )
    } else {
        (
            format!("Cancel schedule for {subject} and move it to Stash"),
            format!("Discard scheduled email: {subject}"),
        )
    };
    let panel = col()
        .w(COLUMN)
        .h(height)
        .fill(look.theme.card)
        .child(button(
            CANCEL,
            cancel,
            &ARCHIVE_RESTORE,
            Command::ScheduledCancel,
        ))
        .child(button(
            DISCARD,
            discard,
            &TRASH_2,
            Command::ScheduledDiscard,
        ));
    parts::actions(look, height, &[2], panel)
}
