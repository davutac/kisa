//! One message of the conversation: its header, which folds it, and what is under it.

use super::attachments::attachments;
use super::bodies::{self, BodyId, Part};
use super::body_view::body;
use super::conversation::{FOLD, FOLDED, Step};
use super::images_notice::images_notice;
use super::participants::participants;
use super::quotes::quotes;
use crate::hotkeys::{self, Command};
use crate::ui::Ui;
use crate::windows::{TITLEBAR_HEIGHT, WindowId};
use kisa_contracts::{MessageId, ThreadMessage};
use kisa_kit::collapse::unfold;
use kisa_kit::icons::lucide::CHEVRON_DOWN;
use kisa_kit::island::{shown, still};
use kisa_kit::motion::{TW, secs};
use kisa_kit::paint::{corners_over, radius};
use kisa_kit::theme::pct;
use kisa_kit::{Look, font};
use rune::{
    Anim, Color, Current, Cursor, El, PointerButton, PointerEvent, Transition, Tx, col, el, icon,
    row, text,
};

/// How far under the top of the page a message comes to stand when the keyboard goes to it, clear of
/// the labels that stay there.
const MARGIN: f32 = 80.0;
const EDGE: Option<f32> = Some(0.0);
/// The page's margins beside the messages, and a message's own.
pub const SIDE: f32 = 16.0;
pub const INSET: f32 = 16.0;
/// The last message rounds off the page's end.
const ROUND: [f32; 4] = [0.0, 0.0, radius::XL, radius::XL];

/// The button that covers a message's header.
fn header_key(id: &MessageId) -> String {
    format!("message-{id}")
}

fn article_key(id: &MessageId) -> String {
    format!("article-{id}")
}

pub fn message(ui: &Ui, win: WindowId, look: Look, message: &ThreadMessage, is_last: bool) -> El {
    let Some(reader) = ui.reader(win) else {
        return el();
    };
    let is_expanded = reader.conversation.is_expanded(&message.id);
    let is_unfolded = reader.conversation.is_unfolded(&message.id);
    let round = is_last.then(|| corners_over(ROUND, look.theme.background).key("corners"));
    // Shut, it ends with its header, whose outline then goes round the same corners.
    let radii = if is_last && !is_unfolded {
        ROUND
    } else {
        [0.0; 4]
    };
    let slide = if reader.conversation.is_at_once(&message.id) {
        Anim::INSTANT
    } else {
        look.motion.css_safe(FOLD.as_secs_f32(), TW)
    };
    let panel = is_unfolded.then(|| panel(ui, win, look, message));
    col()
        .key(article_key(&message.id))
        .role("article")
        .w_full()
        .items_stretch()
        .clip_x()
        .clip_y()
        .child(header(ui, win, look, message, is_expanded, radii))
        .child(fold("fold", is_expanded, slide, panel))
        .children(round)
}

/// The bar down the selected message's edge, through its header and what is under it. It marks what a
/// reply or forward is about among several open messages.
fn bar(ui: &Ui, win: WindowId, look: Look, message: &ThreadMessage) -> Option<El> {
    let reader = ui.reader(win)?;
    if reader.thread.as_ref()?.messages.len() < 2 {
        return None;
    }
    let line = el()
        .key("selection-bar")
        .pin(EDGE, EDGE, None, EDGE)
        .w(2.0)
        .fill(pct(look.theme.foreground, 0.65))
        .a11y_hidden()
        .inert();
    let is_selected = reader.conversation.is_selected(&message.id);
    let curve = look.motion.css_transition(secs::DEFAULT);
    Some(shown(line, is_selected, curve))
}

/// The place under a header, or of a quote, which slides open and shut. It is there with nothing in
/// it too, or it would have nothing to open from. What is in it stays whole and is cut off: a web
/// view can only be moved and cut, not faded.
pub(super) fn fold(key: impl Into<String>, is_open: bool, slide: Anim, panel: Option<El>) -> El {
    let place = col()
        .key(key.into())
        .w_full()
        .items_stretch()
        .animated_changes()
        .transition(Transition::none())
        .animated_height_auto(is_open, slide)
        .children(panel.map(still));
    if is_open { place } else { place.inert() }
}

fn header(
    ui: &Ui,
    win: WindowId,
    look: Look,
    message: &ThreadMessage,
    is_expanded: bool,
    radii: [f32; 4],
) -> El {
    let theme = look.theme;
    let is_selected = ui
        .reader(win)
        .is_some_and(|reader| reader.conversation.is_selected(&message.id));
    let curve = look.motion.css_transition(secs::DEFAULT);
    // The time tells apart two messages from one sender.
    let dates = ui.clock.dates();
    let sent_at = dates.detailed_mail_date(message.sent_at, ui.clock.now());

    let verb = if is_expanded { "Collapse" } else { "Expand" };
    let mut face = el()
        .key(header_key(&message.id))
        .pin(EDGE, EDGE, EDGE, EDGE)
        .corners(radii)
        .fill(Color::TRANSPARENT)
        .hover_fill(pct(theme.foreground, 0.04))
        .hover_motion(curve, curve)
        .cursor(Cursor::Pointer)
        .focus_ring(2.0, -2.0, theme.ring);
    if is_selected {
        let keys = hotkeys::hint(ui, Command::ThreadToggleMessage);
        face = face.current(Current::True).shortcut_hint(keys.join(" "));
    }
    let id = message.id.clone();
    let trigger = rune_headless::Button::new(face)
        .label(format!("{verb} message from {}, {sent_at}", message.from))
        .expanded(is_expanded)
        .on_press(move |ui: &mut Ui, tx: &mut Tx| {
            ui.reader_mut(win).conversation.toggle(&id);
            folded(ui, win, tx);
        })
        .build();

    // Two fills that fade into each other, as the one colour does in the Electron app.
    let fill = |color: Color, is_shown: bool| {
        let layer = el().pin(EDGE, EDGE, EDGE, EDGE).fill(color).a11y_hidden();
        shown(layer.inert(), is_shown, curve)
    };
    let picture = ui
        .reader(win)
        .and_then(|reader| reader.pictures.get(&message.id))
        .map(super::participants::picture);
    let turned = if is_expanded {
        std::f32::consts::PI
    } else {
        0.0
    };
    let when = row()
        .items_center()
        .gap(6.0)
        .pt(2.0)
        .child(
            text(sent_at)
                .font(font::tabular(font::XS))
                .color(theme.muted_foreground)
                .label(dates.exact(message.sent_at)),
        )
        .child(
            icon(&CHEVRON_DOWN, 12.0)
                .color(theme.muted_foreground)
                .animated_changes()
                .rotate(turned)
                .rotate_motion(look.motion.css_transition(secs::DEFAULT)),
        );
    col()
        .key("header")
        .w_full()
        .items_stretch()
        .child(fill(theme.card, !is_selected))
        .child(fill(pct(theme.foreground, 0.07), is_selected))
        // Under the outline of the button, which has the same edge.
        .children(bar(ui, win, look, message))
        .child(trigger)
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .items_start()
                .gap(12.0)
                .px(INSET)
                .py(12.0)
                .child(participants(ui, win, look, message, picture))
                .child(when),
        )
}

fn panel(ui: &Ui, win: WindowId, look: Look, message: &ThreadMessage) -> El {
    let is_selected = ui
        .reader(win)
        .is_some_and(|reader| reader.conversation.is_selected(&message.id));
    let has_blocked_images = ui
        .reader(win)
        .and_then(|reader| reader.bodies.parts(&message.id))
        .is_some_and(|parts| parts.has_remote_images)
        && !bodies::allows_images(ui, win, message, Part::Own);
    let id = message.id.clone();
    let of = BodyId::new(&message.id, Part::Own);
    let notice = has_blocked_images.then(|| images_notice(win, look, message));
    // The notice belongs to the body, so it shares its card.
    let card = col()
        .key("card")
        .w_full()
        .min_w(0.0)
        .items_stretch()
        .fill(look.theme.card)
        .child(unfold(look, "images-place", notice))
        .child(body(ui, win, look, message, &of, is_selected))
        .children(quotes(ui, win, look, message));
    col()
        .key("panel")
        .w_full()
        .items_stretch()
        .gap(1.0)
        .pt(1.0)
        // A press anywhere in an open message selects it, as its header does, without opening or
        // closing it. Presses inside a web view arrive as its own event.
        .on_any_press(
            move |ui: &mut Ui, _: PointerButton, at: PointerEvent, tx: &mut Tx| {
                let is_inside = (0.0..at.w).contains(&at.x) && (0.0..at.h).contains(&at.y);
                let reader = ui.reader_mut(win);
                // Not where the page has scrolled it under the titlebar and what stays below that.
                let top = reader.viewport[1].max(TITLEBAR_HEIGHT) + reader.stuck_height;
                let is_visible = at.window_y >= top;
                if !(is_inside && is_visible && reader.conversation.select(&id)) {
                    tx.live_only();
                }
            },
        )
        .child(card)
        .children(attachments(ui, win, look, message))
        .children(bar(ui, win, look, message))
}

// ---------------------------------------------------------------- Folding, and going to a message

/// To be called after messages were expanded or collapsed. What was collapsed keeps its web view
/// until it has slid shut.
fn folded(ui: &mut Ui, win: WindowId, tx: &mut Tx) {
    bodies::sync(ui, win, tx);
    let Some(change) = ui.reader(win).and_then(|it| it.conversation.closing()) else {
        return;
    };
    let opening = ui.reader_mut(win).opening;
    ui.after(win, FOLDED, move |ui, tx| {
        let reader = ui.reader_mut(win);
        if reader.opening == opening && reader.conversation.closed(change) {
            bodies::sync(ui, win, tx);
        } else {
            tx.live_only();
        }
    });
}

/// Expands and selects a message, gives it the keyboard and brings it to the top. It is open at
/// once: the page jumps to it, and must be long enough for that.
pub fn go_to(ui: &mut Ui, win: WindowId, id: &MessageId, tx: &mut Tx) {
    ui.reader_mut(win).conversation.open(id);
    bring_to_top(ui, win, id, tx);
}

fn bring_to_top(ui: &mut Ui, win: WindowId, id: &MessageId, tx: &mut Tx) {
    folded(ui, win, tx);
    bodies::release_focus(ui, win);
    tx.focus_when_shown(header_key(id), true);
    tx.scroll_key_to(article_key(id), MARGIN);
}

pub fn step(ui: &mut Ui, win: WindowId, step: Step, tx: &mut Tx) {
    let Some(reader) = ui.reader(win) else {
        return;
    };
    if let Some(id) = reader.conversation.neighbour(&reader.message_ids(), step) {
        go_to(ui, win, &id, tx);
    }
}

pub fn toggle_selected(ui: &mut Ui, win: WindowId, tx: &mut Tx) {
    let conversation = &mut ui.reader_mut(win).conversation;
    let Some(id) = conversation.selected().cloned() else {
        return;
    };
    conversation.toggle(&id);
    if conversation.is_expanded(&id) {
        bring_to_top(ui, win, &id, tx);
        return;
    }
    folded(ui, win, tx);
    focus_selected(ui, win, tx);
}

pub fn toggle_all(ui: &mut Ui, win: WindowId, tx: &mut Tx) {
    let reader = ui.reader_mut(win);
    let ids = reader.message_ids();
    reader.conversation.toggle_all(&ids);
    folded(ui, win, tx);
    focus_selected(ui, win, tx);
}

/// Gives the keyboard to the selected message's header, and shows it if it is out of view.
pub fn focus_selected(ui: &mut Ui, win: WindowId, tx: &mut Tx) {
    let selected = ui.reader(win).and_then(|r| r.conversation.selected());
    let Some(key) = selected.map(header_key) else {
        return;
    };
    bodies::release_focus(ui, win);
    tx.focus_when_shown(key.clone(), true);
    tx.scroll_into_view(key);
}
