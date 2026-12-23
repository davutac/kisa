//! What can be done with the open conversation as a whole. In the main window the buttons stand in the
//! titlebar; a conversation window has them in a card over the messages, with the subject.

use super::commands::{self, Offer};
use super::icon_button::{IconButton, icon_button};
use crate::hotkeys::{self, Command};
use crate::shell::tip::Tip;
use crate::shell::{TITLEBAR_SLOT, title_actions};
use crate::ui::Ui;
use crate::windows::{MAIN, WindowId};
use kisa_contracts::MailThread;
use kisa_kit::icons::lucide::{
    ARCHIVE, ARCHIVE_RESTORE, INBOX, MAIL, MAIL_OPEN, SHIELD_ALERT, SQUARE_ARROW_OUT_UP_RIGHT,
    STAR, STAR_FILLED, TRASH_2,
};
use kisa_kit::paint::radius;
use kisa_kit::theme::pct;
use kisa_kit::ui::button::Button;
use kisa_kit::ui::toggle::{PressedLook, Toggle};
use kisa_kit::{Look, font};
use rune::{Cx, El, Icon, Side, TextStyle, Tx, col, el, row, text};

/// From this width of the titlebar on, the date has room beside the subject.
const WIDE_TITLEBAR: f32 = 672.0;
/// The same for a conversation window's card.
const WIDE_CARD: f32 = 576.0;
pub const NO_SUBJECT: &str = "(No subject)";

/// The open conversation's date and buttons, for the end of the main window's titlebar. Nothing while
/// there is no conversation to act on yet.
pub fn titlebar_actions(ui: &Ui, look: Look, cx: &mut Cx<Ui>, layer: &mut Vec<El>) -> Option<El> {
    let thread = ui.reader(MAIN)?.thread()?;
    let is_wide = cx
        .layout_with(TITLEBAR_SLOT, |[_, _, width, _]| width > WIDE_TITLEBAR)
        .unwrap_or_default();
    let mut actions = Vec::new();
    actions.extend(date(ui, look, layer, MAIN, thread, font::XS, 4.0).filter(|_| is_wide));
    actions.extend(buttons(ui, look, layer, MAIN, thread));
    Some(title_actions(actions).pl(12.0))
}

/// The card at the top of a conversation window. It stays in view while the messages scroll.
pub fn window_card(
    ui: &Ui,
    win: WindowId,
    look: Look,
    width: f32,
    thread: &MailThread,
    layer: &mut Vec<El>,
) -> El {
    let theme = look.theme;
    let subject = if thread.subject.is_empty() {
        NO_SUBJECT
    } else {
        &thread.subject
    };
    let title = text(subject)
        .font(font::semibold(font::LG))
        .color(theme.foreground)
        .selectable(true)
        .truncate()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .role("heading")
        .help_when_truncated(subject);
    let mut actions = Vec::new();
    actions.extend(date(ui, look, layer, win, thread, font::SM, 8.0).filter(|_| width > WIDE_CARD));
    actions.extend(buttons(ui, look, layer, win, thread));
    let card = row()
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(8.0)
        .padding(16.0)
        .fill(theme.card)
        .corners([radius::XL, radius::XL, 0.0, 0.0])
        .child(title)
        .child(row().items_center().gap(4.0).children(actions));
    stuck(look, card).role("banner")
}

/// Holds something at the top of the page. The strip under it covers the gap to the first message,
/// which would otherwise let the ones scrolling behind it show through.
pub fn stuck(look: Look, content: El) -> El {
    let background = look.theme.background;
    col()
        .w_full()
        .items_stretch()
        .sticky_top(0.0)
        .fill(background)
        .child(content)
        .child(
            el().pin(Some(0.0), None, Some(0.0), Some(-1.0))
                .h(1.0)
                .fill(background)
                .a11y_hidden(),
        )
}

/// When the last message came. The message headers have the time in detail, so this one is short.
fn date(
    ui: &Ui,
    look: Look,
    layer: &mut Vec<El>,
    win: WindowId,
    thread: &MailThread,
    style: TextStyle,
    room: f32,
) -> Option<El> {
    let at = thread.messages.last()?.sent_at;
    let dates = ui.clock.dates();
    let exact = dates.exact(at);
    let date = text(dates.mail_date(at, ui.clock.now()))
        .key("thread-date")
        .font(font::tabular(style))
        .color(look.theme.muted_foreground)
        .mr(room)
        .label(exact.clone());
    Some(tip(ui, win, look, layer, "thread-date", date, &exact, None))
}

fn buttons(
    ui: &Ui,
    look: Look,
    layer: &mut Vec<El>,
    win: WindowId,
    thread: &MailThread,
) -> Vec<El> {
    let offer = Offer::of(ui, thread);
    let mut buttons = Vec::new();
    let mut add = |command: Command, label: &str, art: &'static Icon| {
        let key = format!("thread-action-{label}");
        let button = Button::icon_only(&*key, label, art)
            .on_press(run(win, command))
            .build(look);
        tip(ui, win, look, layer, &key, button, label, Some(command))
    };
    if offer.not_spam {
        buttons.push(add(Command::ThreadNotSpam, "Not spam", &INBOX));
    }
    if offer.archive {
        buttons.push(add(Command::ThreadArchiveThread, "Archive", &ARCHIVE));
    }
    if offer.move_to_inbox {
        let command = Command::ThreadArchiveThread;
        buttons.push(add(command, "Move to Inbox", &ARCHIVE_RESTORE));
    }
    let star_at = buttons.len();
    let (read, art) = if offer.is_unread {
        ("Mark as read", &MAIL_OPEN)
    } else {
        ("Mark as unread", &MAIL)
    };
    buttons.push(add(Command::ThreadToggleThreadRead, read, art));
    if offer.report_spam {
        buttons.push(add(Command::ThreadReportSpam, "Report spam", &SHIELD_ALERT));
    }
    let delete = if offer.deletes_forever {
        "Delete forever"
    } else {
        "Move to trash"
    };
    let pop_out = (win == MAIN).then(|| {
        let command = Command::ThreadPopout;
        add(command, "Open in new window", &SQUARE_ARROW_OUT_UP_RIGHT)
    });
    buttons.push(delete_button(ui, win, look, layer, delete));
    if offer.star {
        buttons.insert(star_at, star_button(ui, win, look, layer, offer.is_starred));
    }
    if let Some(pop_out) = pop_out {
        // A window action, kept apart from the mail actions so that a slip cannot trash the
        // conversation.
        buttons.push(
            el().size(1.0, 16.0)
                .mx(4.0)
                .fill(look.theme.border)
                .a11y_hidden(),
        );
        buttons.push(pop_out);
    }
    buttons
}

fn run(win: WindowId, command: Command) -> impl Fn(&mut Ui, &mut Tx) + 'static {
    move |ui, tx| commands::run(ui, win, command, tx)
}

fn star_button(ui: &Ui, win: WindowId, look: Look, layer: &mut Vec<El>, is_starred: bool) -> El {
    let key = "thread-action-star";
    let (label, art) = if is_starred {
        ("Remove star", &STAR_FILLED)
    } else {
        ("Star", &STAR)
    };
    let mut toggle = Toggle::new(key, "Star", is_starred)
        .icon(art)
        .pressed_look(PressedLook::Same)
        .on_toggle(run(win, Command::ThreadToggleThreadStar));
    if is_starred {
        toggle = toggle.face(|face| face.ink(look.theme.mail_star));
    }
    let command = Some(Command::ThreadToggleThreadStar);
    tip(
        ui,
        win,
        look,
        layer,
        key,
        toggle.build(look),
        label,
        command,
    )
}

fn delete_button(ui: &Ui, win: WindowId, look: Look, layer: &mut Vec<El>, label: &str) -> El {
    let key = "thread-action-delete";
    let red = look.theme.destructive;
    let button = IconButton {
        key: key.to_owned(),
        name: label.to_owned(),
        art: &TRASH_2,
        side: 28.0,
        icon: 14.0,
        ink: look.theme.foreground,
        hover_ink: red,
        hover_fill: pct(red, look.theme.pick(0.1, 0.2)),
    };
    let command = Command::ThreadTrashThread;
    let button = icon_button(look, button, run(win, command));
    tip(ui, win, look, layer, key, button, label, Some(command))
}

/// A tooltip under a control. The shell's own exist in the main window only.
#[expect(
    clippy::too_many_arguments,
    reason = "a control, its place and its words"
)]
fn tip(
    ui: &Ui,
    win: WindowId,
    look: Look,
    layer: &mut Vec<El>,
    key: &str,
    control: El,
    words: &str,
    command: Option<Command>,
) -> El {
    if win == MAIN {
        let mut tip = Tip::new(Side::Bottom, words);
        if let Some(command) = command {
            tip = tip.command(command);
        }
        return tip.on(ui, look, layer, key, control);
    }
    let control = match command {
        Some(command) => hotkeys::help(ui, control, words, command, None),
        None => control.help(words),
    };
    control.help_side(Side::Bottom)
}
