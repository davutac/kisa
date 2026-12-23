//! What can be done with the email in the form, at the end of the titlebar: put it aside, send it, or
//! say when it goes. A scheduled email can be thrown away, saved, sent now or given another time.

use super::letter::{Message, Work, letter};
use super::{schedule, schedule_menu, scheduled, send, stash, stash_picker};
use crate::hotkeys::{self, Command};
use crate::scheduled::quiet::{Quiet, quiet_destructive};
use crate::shell::TITLEBAR_SLOT as SLOT;
use crate::ui::Ui;
use kisa_contracts::EpochMs;
use kisa_kit::icons;
use kisa_kit::icons::lucide::{ARCHIVE, CALENDAR_CLOCK, SAVE, SEND, TRASH_2, X};
use kisa_kit::paint::radius;
use kisa_kit::theme::pct;
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::kbd::kbd;
use kisa_kit::{Look, font};
use kisa_shared::schedule::time_zone_name;
use rune::{Color, Cx, El, LiveRegion, Tx, row, text};

/// Up to these widths of the strip Send goes without its keys, and Save without its word.
const NO_KEYS: f32 = 576.0;
const NO_SAVE: f32 = 512.0;
const SEND_KEY: &str = schedule::SEND_KEY;

pub(super) fn view(ui: &Ui, look: Look, cx: &mut Cx<Ui>, layer: &mut Vec<El>) -> Vec<El> {
    let compose = &ui.main().compose;
    let strip = cx.layout_with(SLOT, |rect| rect[2]).unwrap_or(f32::MAX);
    let is_scheduled = compose.scheduled.is_some();
    let is_busy = is_sending(ui);
    let mut actions = Vec::new();
    if is_scheduled {
        actions.push(overdue(ui, look));
        actions.push(discard(ui, look, is_busy));
        actions.push(save(ui, look, strip > NO_SAVE));
    } else {
        actions.push(put_aside(ui, look));
        actions.extend(stash_picker::view(ui, look, layer));
    }
    let stored = compose.scheduled.as_ref().map(|it| it.item.scheduled_at);
    if let Some(at) = compose.delivery.picked.or(stored) {
        actions.push(time(ui, look, at, is_scheduled, is_busy));
    }
    actions.push(
        row()
            .role("group")
            .label("Send options")
            .gap(1.0)
            .child(primary(ui, look, strip > NO_KEYS))
            .child(schedule_menu::view(ui, look, is_busy, layer)),
    );
    actions
}

fn is_sending(ui: &Ui) -> bool {
    letter(ui, Message::New.into())
        .is_some_and(|letter| matches!(letter.work, Some(Work::Sending | Work::Scheduling)))
}

fn put_aside(ui: &Ui, look: Look) -> El {
    let command = Command::ComposerStash;
    let button = Button::icon_only("compose-put-aside", "Stash draft", &ARCHIVE)
        .ink(look.theme.muted_foreground)
        // With nothing to put aside the command opens the list, which has a button of its own.
        .disabled(!stash::can_stash(ui) || ui.main().compose.letter.is_empty())
        .on_press(|ui: &mut Ui, tx: &mut Tx| stash::stash(ui, tx))
        .build(look)
        // The caret stays where it is, for the next email.
        .preserve_focus_on_press(true);
    hotkeys::help(ui, button, command.label(), command, None)
}

fn discard(ui: &Ui, look: Look, is_busy: bool) -> El {
    let button = quiet_destructive(
        look,
        "compose-discard".to_owned(),
        "Permanently discard scheduled email".to_owned(),
        &TRASH_2,
        &Quiet {
            ink: look.theme.muted_foreground,
            icon: 14.0,
            edge: 0.0,
            radius: radius::MD,
        },
    )
    .disabled(is_busy)
    .on_press(|ui: &mut Ui, _: &mut Tx| scheduled::discard(ui))
    .build(look)
    .size(28.0, 28.0);
    let command = Command::ComposerDiscard;
    hotkeys::help(ui, button, "Discard scheduled email", command, None)
}

fn save(ui: &Ui, look: Look, has_word: bool) -> El {
    let mut button = Button::new("compose-save")
        .name("Save")
        .variant(Variant::Ghost)
        .icon(&SAVE)
        .px(8.0)
        .ink(look.theme.muted_foreground)
        .disabled(!(scheduled::can_save(ui) && scheduled::is_dirty(ui)))
        .on_press(|ui: &mut Ui, tx: &mut Tx| scheduled::save(ui, tx));
    if has_word {
        button = button.label("Save");
    }
    let command = Command::ComposerStash;
    let button = button.build(look);
    hotkeys::help(ui, button, "Save scheduled email", command, None)
}

/// Read out as soon as it is so. The email still goes, so there is nothing to do about it.
fn overdue(ui: &Ui, look: Look) -> El {
    let words = "Send time passed";
    let rest = "while you were editing. It will send when you save or close.";
    let place = row().live_region(LiveRegion::Polite);
    if !scheduled::is_overdue(ui) {
        // Out of the row, which has a gap between any two.
        return place.pin(Some(0.0), None, None, Some(0.0));
    }
    place
        .px(6.0)
        .label(format!("{words} {rest}"))
        .child(
            text(words)
                .font(font::XS)
                .color(look.theme.muted_foreground),
        )
        .help(format!("{words} {rest}"))
}

/// When it goes, and a way to take that back.
fn time(ui: &Ui, look: Look, at: EpochMs, is_scheduled: bool, is_busy: bool) -> El {
    let theme = look.theme;
    let dates = ui.clock.dates();
    let when = dates.date_time(at);
    let what = match (is_scheduled, ui.main().compose.delivery.picked.is_some()) {
        (false, _) => "Selected send time",
        (true, true) => "Selected reschedule time",
        (true, false) => "Scheduled send time",
    };
    let chip = row()
        .h(28.0)
        .items_center()
        .gap(6.0)
        .pl(8.0)
        .pr(2.0)
        .radius(radius::MD)
        .fill(pct(theme.muted, 0.5))
        .child(icons::stroke(&CALENDAR_CLOCK, 14.0, 2.0).color(theme.muted_foreground))
        .child(
            text(when.clone())
                .label(format!("{what}: {when}"))
                .font(font::tabular(font::medium(font::XS)))
                .color(theme.foreground)
                .help(format!("{when} ({})", time_zone_name(dates.time_zone()))),
        );
    if is_scheduled || is_busy {
        return chip;
    }
    let name = "Clear selected send time";
    let clear = Button::icon_only("compose-clear-time", name, &X)
        .size(Size::IconXs)
        .ink(theme.muted_foreground)
        .on_press(|ui: &mut Ui, tx: &mut Tx| schedule::clear(ui, tx))
        .build(look);
    let command = Command::ComposerClearSchedule;
    chip.child(hotkeys::help(ui, clear, name, command, None))
}

/// The big button. While it can do nothing it is not the loudest thing on the page.
fn primary(ui: &Ui, look: Look, has_keys: bool) -> El {
    let compose = &ui.main().compose;
    let is_scheduled = compose.scheduled.is_some();
    let picked = compose.delivery.picked;
    let (label, name) = match (is_scheduled, picked.is_some()) {
        (false, false) => ("Send", "Send email"),
        (false, true) => ("Schedule", "Schedule email"),
        (true, false) => ("Send now", "Send now"),
        (true, true) => ("Reschedule", "Reschedule email"),
    };
    let command = if picked.is_some() {
        Command::ComposerSchedule
    } else {
        Command::ComposerSend
    };
    let can_send = send::can_send(ui, false);
    let corner = Size::Default.radius();
    let mut button = Button::new(SEND_KEY)
        .label(label)
        .name(name)
        .icon(if picked.is_some() {
            &CALENDAR_CLOCK
        } else {
            &SEND
        })
        .variant(if can_send {
            Variant::Default
        } else {
            Variant::Secondary
        })
        .px(10.0)
        .corners([corner, 0.0, 0.0, corner])
        .disabled(!can_send)
        .on_press(|ui: &mut Ui, tx: &mut Tx| send::deliver(ui, tx));
    if has_keys {
        button = button.end(send_keys(ui, look, command).fill(key_shade(look, can_send)));
    }
    let title = match picked {
        Some(at) => {
            let verb = if is_scheduled {
                "Reschedule"
            } else {
                "Schedule"
            };
            format!("{verb} for {}", ui.clock.dates().date_time(at))
        }
        None => command.label().to_owned(),
    };
    hotkeys::help(ui, button.build(look), &title, command, None)
}

/// The square behind the keys of a page's main button, which is filled while it can run.
pub(crate) fn key_shade(look: Look, can_run: bool) -> Color {
    if can_run {
        pct(look.theme.primary_foreground, 0.15)
    } else {
        look.theme.muted
    }
}

/// The keys inside a button. There is room for one shortcut; the tooltip has them all.
pub(crate) fn send_keys(ui: &Ui, look: Look, command: Command) -> El {
    let first = hotkeys::hint(ui, command).into_iter().next();
    row()
        .ml(8.0)
        .children(first.map(|keys| kbd(look, keys)))
        .a11y_hidden()
}
