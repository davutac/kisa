//! One scheduled email in the list: to whom, when, what, and what is wrong with it.

use super::actions::{self, can_act};
use super::list::Row;
use super::notice::Notice;
use super::quiet::{Quiet, quiet_destructive};
use super::scroll::LIST;
use super::selection::{CANCEL, DISCARD};
use crate::hotkeys::{self, Command};
use crate::ui::Ui;
use kisa_contracts::{AccountId, AccountProvider, ScheduledAttachment, ScheduledKey};
use kisa_contracts::{DeliveryState, ScheduledSummary};
use kisa_kit::glide::glide_row;
use kisa_kit::icons::lucide::{ARCHIVE_RESTORE, PAPERCLIP, TRASH_2, TRIANGLE_ALERT, USER_ROUND};
use kisa_kit::island::{fade, shown, still};
use kisa_kit::paint::radius;
use kisa_kit::spinner::spinner;
use kisa_kit::theme::pct;
use kisa_kit::ui::badge::count;
use kisa_kit::ui::button::{Button, Variant};
use kisa_kit::{Look, font, icons};
use kisa_shared::attachment::attachment_type_label;
use rune::{AnimExt, Color, El, Icon, Tx, col, el, row, text};

/// The buttons, one above the other.
const ACTIONS: f32 = 48.0;
/// The content makes room for the buttons, or takes it back.
const SLIDE: f32 = 0.26;
const ACTIONS_FADE: f32 = 0.18;
const ACTIONS_DELAY: f32 = 0.05;
const PILLS: usize = 3;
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
        open = open.child(
            el().pin(Some(0.0), Some(0.0), None, Some(0.0))
                .w(2.0)
                .fill(pct(theme.foreground, 0.65)),
        );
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
    let room = if is_revealed { ACTIONS } else { 0.0 };
    let slide = look.motion.motion_tween(SLIDE);
    let hovered = item.key.clone();
    let face = el()
        .w_full()
        .h(height)
        .child(state.rooms.uncover(&key, room, slide, buttons, sheet))
        .on_hover_change(move |ui: &mut Ui, is_over, _| {
            let current = &mut ui.main_mut().scheduled.hovered;
            if is_over {
                *current = Some(hovered.clone());
            } else if current.as_ref() == Some(&hovered) {
                *current = None;
            }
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
        Self {
            spoken: format!(
                "Edit scheduled email: {subject}, from {account}, to {recipients}, {delivery}"
            ),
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
    if !item.attachments.is_empty() {
        lines = lines.child(attachments(look, &item.attachments));
    }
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
                .min_w(0.0),
        )
        .help(format!("To {}", words.recipients));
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
        .child(account_chip(ui, look, &item.key.account_id))
        .child(date.ml(4.0))
}

/// Which account an email is sent from. One that is no longer connected keeps the icon of a person.
fn account_chip(ui: &Ui, look: Look, account_id: &AccountId) -> El {
    let theme = look.theme;
    let account = ui.data.accounts.get(account_id);
    let art = match account.map_or(AccountProvider::Imap, |account| account.provider) {
        AccountProvider::Gmail => icons::gmail(12.0),
        AccountProvider::Icloud => icons::icloud(look, 12.0),
        AccountProvider::Outlook => icons::outlook(12.0),
        AccountProvider::Imap => {
            icons::stroke(&USER_ROUND, 12.0, 2.0).color(theme.muted_foreground)
        }
    };
    row()
        .shrink()
        .min_w(0.0)
        .max_w_frac(0.35)
        .items_center()
        .gap(4.0)
        .child(art)
        .child(
            text(account_id.as_str().to_owned())
                .font(font::sized(11.0, font::leading::RELAXED))
                .color(theme.muted_foreground)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
}

fn attachments(look: Look, all: &[ScheduledAttachment]) -> El {
    let mut line = row()
        .label("Attachments")
        .role("group")
        .w_full()
        .min_w(0.0)
        .pt(4.0)
        .items_center()
        .gap(6.0)
        .children(all.iter().take(PILLS).map(|one| pill(look, one)));
    let more = all.len().saturating_sub(PILLS);
    if more > 0 {
        let plural = if more == 1 { "" } else { "s" };
        let badge = count(look, format!("+{more}"));
        line = line.child(badge.label(format!("{more} more attachment{plural}")));
    }
    line
}

fn pill(look: Look, attachment: &ScheduledAttachment) -> El {
    let theme = look.theme;
    let kind = attachment_type_label(&attachment.filename, &attachment.media_type);
    let ink = pct(theme.foreground, 0.8);
    let name = format!("{} ({kind})", attachment.filename);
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
    row()
        .h(24.0)
        .max_w(256.0)
        .shrink()
        .min_w(0.0)
        .px(9.0)
        .items_center()
        .gap(6.0)
        .radius(radius::SM)
        .fill(theme.card)
        .border(1.0, theme.border)
        .label(name)
        .child(icons::stroke(&PAPERCLIP, 12.0, 2.0).color(ink))
        .child(
            text(attachment.filename.clone())
                .font(font::medium(font::XS))
                .color(ink)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
        .child(kind)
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
        row().w(ACTIONS).h(each).child(button)
    };
    let cancel = format!("Cancel schedule for {subject} and move it to Stash");
    let discard = format!("Discard scheduled email: {subject}");
    let panel = col()
        .w(ACTIONS)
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
    let shell = el()
        .key("actions")
        .pin(None, Some(0.0), Some(0.0), None)
        .size(ACTIONS, height);
    let curve = look.motion.motion_tween(ACTIONS_FADE).delay(ACTIONS_DELAY);
    fade(shell, curve, still(panel))
}
