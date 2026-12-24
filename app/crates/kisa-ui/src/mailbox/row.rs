//! One conversation of the list: its day's heading if it opens a day, who wrote, the subject, the
//! first words, attachments, and what can be done to it.

use super::labels::{self, pills};
use super::list::{HEADING, Row};
use super::quick_actions::QuickActions;
use super::scroll::LIST;
use super::selection::{self, SLOP};
use super::sender::{Sender, dot_room, provider};
use super::{attachments, copy_code, row_key};
use crate::clock;
use crate::data::label_names::{SENT, STARRED, has};
use crate::rows::{self, parts};
use crate::ui::Ui;
use kisa_contracts::ThreadSummary;
use kisa_kit::collapse::Width;
use kisa_kit::glide::glide_row;
use kisa_kit::icons::{self, lucide::MESSAGES_SQUARE};
use kisa_kit::motion::secs;
use kisa_kit::theme::pct;
use kisa_kit::{Look, font};
use rune::{El, Tx, col, el, memo, row, text};

/// The height of a day's heading. The rows know it as a point less, since it covers a line.
const BAND: f32 = HEADING + 1.0;
const PADDING: f32 = 12.0;

/// What all rows of the list on screen have in common.
pub(super) struct Shared<'a> {
    pub omitted: Option<&'a str>,
    pub shows_account: bool,
    /// What the rows' dates are written by.
    pub clock: clock::Stamp,
}

/// How a row stands in the list right now.
struct Standing {
    is_selected: bool,
    is_checked: bool,
    is_active: bool,
    shows_actions: bool,
    /// How far it is drawn back from its buttons.
    room: Width,
    /// The room of its unread dot.
    dot: Width,
}

/// `Receipt in jo@example.com`: tells one row's controls from another's, also across accounts.
pub(super) fn control_name(thread: &ThreadSummary, shows_account: bool) -> String {
    let subject = thread.subject.trim();
    let subject = if subject.is_empty() {
        "No subject"
    } else {
        subject
    };
    if shows_account {
        format!("{subject} in {}", thread.account_id)
    } else {
        subject.to_owned()
    }
}

/// The whole row as a screen reader says it.
fn spoken(ui: &Ui, thread: &ThreadSummary, shows_account: bool) -> String {
    let date = ui
        .clock
        .dates()
        .detailed_mail_date(thread.latest_at, ui.clock.now());
    let mut parts = vec![thread.subject.clone(), format!("from {}", thread.from)];
    if shows_account {
        parts.push(format!("in {}", thread.account_id));
    }
    parts.push(date);
    if thread.is_unread {
        parts.push("unread".to_owned());
    }
    if has(&thread.labels, STARRED) {
        parts.push("starred".to_owned());
    }
    if thread.message_count > 1 {
        parts.push(format!("{} messages", thread.message_count));
    }
    if has(&thread.labels, SENT) {
        parts.push("sent".to_owned());
    }
    parts.join(", ")
}

/// A row in its place. It is kept from the build before while nothing it shows has changed, so that
/// moving over the list or scrolling it builds only the rows that differ. `version` has to name all
/// that [`content`] reads besides the row itself, and all that its handlers hold.
pub(super) fn view(ui: &Ui, look: Look, item: &Row, index: usize, shared: &Shared<'_>) -> El {
    let state = &ui.main().mailbox;
    let thread = &*item.thread;
    let key = &item.key;
    let id = row_key(key);

    let is_selected = state.selected.as_ref() == Some(key);
    let is_checked = state.checked.contains(key);
    let is_active = is_selected || state.hovered.as_ref() == Some(key);
    let shows_actions = is_active && state.checked.is_empty();
    let room = if shows_actions {
        QuickActions::of(thread, "").width()
    } else {
        0.0
    };
    let standing = Standing {
        is_selected,
        is_checked,
        is_active,
        shows_actions,
        room: state.rooms.move_to(&id, room),
        dot: state.dots.move_to(&id, dot_room(thread)),
    };

    let account = shared.shows_account.then(|| provider(ui, &key.account_id));
    let version = (
        (look.stamp(), &shared.clock, shared.omitted, account),
        (thread, index, item.top.to_bits(), item.height.to_bits()),
        (item.opens_day, is_selected, is_checked, is_active),
        (shows_actions, standing.room.number(), standing.dot.number()),
        labels::version(ui, thread),
        (
            attachments::opening(ui, key),
            copy_code::is_copied(ui, key),
            (shows_actions && is_selected).then_some(&ui.keymap),
        ),
    );
    let name = format!("row-{id}");
    memo(name.clone(), version, || {
        let content = content(ui, look, item, index, shared, &id, standing);
        glide_row(look, name, item.top, item.height, content)
    })
}

fn content(
    ui: &Ui,
    look: Look,
    item: &Row,
    index: usize,
    shared: &Shared<'_>,
    id: &str,
    standing: Standing,
) -> El {
    let theme = look.theme;
    let thread = &*item.thread;
    let key = &item.key;
    let heading = if item.opens_day { HEADING } else { 0.0 };
    let height = item.height - heading - 1.0;
    let Standing {
        is_selected,
        is_checked,
        is_active,
        shows_actions,
        room,
        dot,
    } = standing;

    let name = control_name(thread, shared.shows_account);
    let top = item.top + heading;
    let sender = Sender {
        thread,
        key,
        top: top + PADDING,
        name: &name,
        dot: &dot,
        is_checked,
        is_revealed: is_active || is_checked,
        shows_account: shared.shows_account,
        omitted: shared.omitted,
    };
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .px(16.0)
        .py(PADDING)
        .gap(2.0)
        .child(sender.view(ui, look))
        .child(subject(ui, look, thread, shared.omitted))
        .child(
            text(thread.snippet.clone())
                .font(font::LIST)
                .color(theme.muted_foreground)
                .truncate()
                .w_full()
                .min_w(0.0),
        )
        .children(attachments::line(ui, look, thread, id));

    let (hovered, pressed, dragged) = (key.clone(), key.clone(), key.clone());
    let cell = row()
        .key(id.to_owned())
        .role("row")
        .row_index(index + 1)
        .label(spoken(ui, thread, shared.shows_account))
        .a11y_selected(is_checked)
        .w_full()
        .h(height)
        .click_slop(SLOP)
        .on_background_press(move |ui: &mut Ui, tx: &mut Tx| selection::activate(ui, &pressed, tx))
        .on_drag(move |ui: &mut Ui, event, tx| {
            let y = top + event.y;
            selection::drag(ui, &dragged, y, false, event, tx);
        })
        .on_hover_change(move |ui: &mut Ui, inside, tx: &mut Tx| {
            rows::hover(&mut ui.main_mut().mailbox.hovered, &hovered, inside, tx);
            selection::expect_hovered(ui);
        });
    let mut sheet = row().items_start().fill(theme.background).child(tint(
        look,
        is_active,
        is_selected,
        is_checked,
    ));
    if thread.has_one_time_code {
        sheet = sheet
            .child(copy_code::button(ui, look, thread, id, &name))
            .child(parts::divider(look).h_full().ml(-1.0));
    }
    sheet = sheet.child(words);
    if is_selected {
        sheet = sheet.child(parts::current_mark(look));
    }

    let actions = shows_actions
        .then(|| QuickActions::of(thread, &name).view(ui, look, thread, id, height, is_selected));
    let slide = look.motion.motion_tween(parts::SLIDE);
    let cell = cell.child(room.uncover(slide, actions, sheet));

    let mut content = col().w_full().h(item.height);
    if item.opens_day {
        let band = day(ui, look, thread.latest_at).mt(-1.0);
        content = content.child(band);
    }
    content
        .child(cell)
        .child(el().w_full().h(1.0).fill(pct(theme.border, 0.6)))
}

/// The shade over the row's ground. One layer changes its strength, so that hovering a row and then
/// ticking it goes from one shade to the next.
fn tint(look: Look, is_active: bool, is_selected: bool, is_checked: bool) -> El {
    let strength = match (is_checked, is_selected, is_active) {
        (true, ..) => 0.1,
        (_, true, _) => 0.07,
        (.., true) => 0.04,
        _ => 0.0,
    };
    el().key("tint")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(look.theme.foreground)
        .animated_changes()
        .opacity(strength)
        .opacity_motion(look.motion.css_transition(secs::POPUP))
        .inert()
        .a11y_hidden()
}

fn subject(ui: &Ui, look: Look, thread: &ThreadSummary, omitted: Option<&str>) -> El {
    let theme = look.theme;
    let words = if thread.subject.is_empty() {
        "(No subject)"
    } else {
        &thread.subject
    };
    let (font, ink) = if thread.is_unread {
        (font::semibold(font::SM), theme.foreground)
    } else {
        (font::SM, pct(theme.foreground, 0.85))
    };
    let mut line = row()
        .w_full()
        .h(20.0)
        .min_w(0.0)
        .items_center()
        .gap(8.0)
        .child(
            text(words.to_owned())
                .font(font)
                .color(ink)
                .truncate()
                .shrink()
                .min_w(0.0),
        );
    if thread.message_count > 1 {
        let ink = theme.muted_foreground;
        let count = text(thread.message_count.to_string()).font(font::tabular(font::XS));
        line = line.child(
            row()
                .items_center()
                .gap(4.0)
                .a11y_hidden()
                .child(icons::stroke(&MESSAGES_SQUARE, 12.0, 2.0).color(ink))
                .child(count.color(ink)),
        );
    }
    line.children(pills(ui, look, thread, omitted))
}

/// A day's heading: in the row that opens the day, and pinned over the list.
pub(super) fn day(ui: &Ui, look: Look, at: i64) -> El {
    let theme = look.theme;
    let line = pct(theme.border, 0.6);
    let edge = |top: bool| {
        el().pin(
            Some(0.0),
            top.then_some(0.0),
            Some(0.0),
            (!top).then_some(0.0),
        )
        .h(1.0)
        .fill(line)
    };
    row()
        .w_full()
        .h(BAND)
        .px(16.0)
        .items_center()
        .fill(theme.background)
        .a11y_hidden()
        .child(
            text(ui.clock.dates().day_heading(at, ui.clock.now()))
                .font(font::medium(font::XS))
                .color(theme.muted_foreground),
        )
        .child(edge(true))
        .child(edge(false))
}

/// Left and Right walk along the current row's buttons, whose first stop is the row itself.
pub(super) fn walk(ui: &mut Ui, is_forward: bool, tx: &mut Tx) -> bool {
    let state = &ui.main().mailbox;
    let Some(thread) = selection::current(ui) else {
        return false;
    };
    let id = row_key(&thread.key());
    let mut stops = Vec::new();
    if thread.has_one_time_code {
        stops.push(copy_code::key(&id));
    }
    stops.push(LIST.to_owned());
    if state.checked.is_empty() {
        stops.extend(QuickActions::of(&thread, "").keys(&id));
    }
    let home = usize::from(thread.has_one_time_code);
    let at = stops
        .iter()
        .position(|stop| tx.focused() == Some(stop.as_str()))
        .unwrap_or(home);
    let to = if is_forward {
        at + 1
    } else if at == 0 {
        return true;
    } else {
        at - 1
    };
    if let Some(stop) = stops.get(to) {
        tx.focus(stop.clone(), true);
    }
    true
}
