//! The conversation as a page: its states, the scroller and what stands in it.

use super::message::{SIDE, message};
use super::message_actions::message_actions;
use super::{bodies, commands, header, skeleton, summary};
use crate::hotkeys::{self, Command};
use crate::preview::classic_bar::LANE;
use crate::shell::back_label;
use crate::ui::Ui;
use crate::windows::{MAIN, WindowId};
use crate::{labels, reply};
use kisa_contracts::MailThread;
use kisa_kit::icons::lucide::MAIL_OPEN;
use kisa_kit::island::still;
use kisa_kit::paint::radius;
use kisa_kit::ui::button::{Button, Variant};
use kisa_kit::ui::empty::Empty;
use kisa_kit::ui::scroll_area::{BarLook, scroll_area};
use kisa_kit::{Look, font};
use rune::{Align, Cx, El, ScrollSpec, Tx, col, el, row, text};

pub const SCROLLER: &str = "conversation-scroll";

pub fn view(ui: &Ui, win: WindowId, look: Look, cx: &mut Cx<Ui>, layer: &mut Vec<El>) -> El {
    let Some(reader) = ui.reader(win) else {
        return el();
    };
    let page = match (&reader.thread, &reader.loading.error) {
        (Some(thread), _) => Some(loaded(ui, win, look, thread, cx, layer)),
        (None, Some(error)) => Some(failed(ui, win, look, error)),
        (None, None) => None,
    };
    let loading = page.is_none().then(|| {
        let count = reader.glimpse.as_ref().map_or(1, |it| it.message_count);
        skeleton::conversation(look, win, count as usize)
    });
    // Another conversation is another page: it starts at its top and is measured anew.
    col()
        .key(format!("conversation-{}", reader.opening))
        .w_full()
        .items_stretch()
        .children(page.map(|page| page.w_full().grow(1.0).shrink().min_h(0.0)))
        .children(loading)
}

fn loaded(
    ui: &Ui,
    win: WindowId,
    look: Look,
    thread: &MailThread,
    cx: &mut Cx<Ui>,
    layer: &mut Vec<El>,
) -> El {
    let Some(reader) = ui.reader(win) else {
        return el();
    };
    bodies::check(ui, win, look.theme.dark);

    let width = reader.viewport[2];
    let summarize = summary::button(ui, win, look, thread, layer);
    let labels = labels::conversation_row(ui, win, look, thread, summarize, layer);
    let mut page = col()
        .w_full()
        .min_w(0.0)
        .items_stretch()
        .gap(1.0)
        .px(SIDE)
        .pb(16.0)
        .role("region");
    if win == MAIN {
        let row = labels.corners([radius::XL, radius::XL, 0.0, 0.0]).mt(4.0);
        page = page.child(measured(win, header::stuck(look, row)));
    } else {
        let card = header::window_card(ui, win, look, width - 2.0 * SIDE, thread, layer);
        page = page.child(measured(win, card)).child(labels);
    }
    page = if thread.messages.is_empty() {
        page.child(
            text("This conversation has no messages.")
                .font(font::SM)
                .color(look.theme.muted_foreground)
                .align(Align::Center)
                .w_full()
                .py(64.0),
        )
    } else {
        // One child, since the page leaves a line between two, also where the summary's place is shut.
        let messages = col()
            .w_full()
            .items_stretch()
            .child(summary::place(ui, win, look, thread))
            .child(messages(ui, win, look, thread));
        page.child(messages)
            .children(
                // A draft, open or closed, has the place of these.
                (!reply::has_draft(ui, win))
                    .then(|| message_actions(ui, win, look))
                    .flatten(),
            )
            .child(reply::view(ui, win, look, cx, layer))
    };
    scrolled(ui, win, look, cx, page)
}

/// What stays at the top says how much of the page it hides.
fn measured(win: WindowId, stuck: El) -> El {
    stuck.on_layout_tx(move |ui: &mut Ui, [_, _, _, height], tx| {
        ui.reader_mut(win).stuck_height = height;
        tx.live_only();
    })
}

fn messages(ui: &Ui, win: WindowId, look: Look, thread: &MailThread) -> El {
    let last = thread.messages.len() - 1;
    let messages = thread
        .messages
        .iter()
        .enumerate()
        .map(|(at, each)| message(ui, win, look, each, at == last));
    col()
        .key("messages")
        .w_full()
        .items_stretch()
        .gap(1.0)
        // How wide a message is laid out, before the first one is made.
        .on_layout_tx(move |ui: &mut Ui, [_, _, width, _], tx| {
            if ui.reader(win).is_some_and(|r| r.bodies.width() == width) {
                tx.live_only();
            } else {
                bodies::width_changed(ui, win, width, tx);
            }
        })
        .children(messages)
}

/// The scroller, with whichever scroll bar the system uses.
fn scrolled(ui: &Ui, win: WindowId, look: Look, cx: &mut Cx<Ui>, page: El) -> El {
    let Some(reader) = ui.reader(win) else {
        return el();
    };
    let scroller = col()
        .key(SCROLLER)
        .scroll(ScrollSpec::default())
        .on_layout_tx(move |ui: &mut Ui, rect, tx| {
            let reader = ui.reader_mut(win);
            if reader.viewport == rect {
                tx.live_only();
            }
            reader.viewport = rect;
        })
        .child(page);
    let page = col().key("conversation").w_full().items_stretch();
    if cx.overlay_scroll_bars() {
        let area = scroll_area(look, SCROLLER, &reader.bar, BarLook::Plain, scroller);
        return page.child(area.w_full().grow(1.0).shrink().min_h(0.0));
    }
    if win == MAIN {
        ui.main().ahead.lane.set(LANE);
    }
    let follow = reader.classic_bar.clone();
    let scroller = scroller
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .chain_scroll_offset(move |at| follow.follow(at));
    page.child(
        row()
            .w_full()
            .grow(1.0)
            .shrink()
            .min_h(0.0)
            .items_stretch()
            .child(scroller)
            .child(reader.classic_bar.view(look, SCROLLER).w(LANE)),
    )
}

fn failed(ui: &Ui, win: WindowId, look: Look, error: &str) -> El {
    let label = if win == MAIN {
        back_label(ui.main().nav.place())
    } else {
        "Close window".to_owned()
    };
    let title = hotkeys::title(ui, Command::ThreadClose, &label);
    let close = Button::new("close-conversation")
        .variant(Variant::Outline)
        .label(label)
        .on_press(move |ui: &mut Ui, tx: &mut Tx| commands::run(ui, win, Command::ThreadClose, tx))
        .build(look)
        .help(title)
        // The kit keeps 16 between the text and what follows it. Here it is 4.
        .mt(-12.0);
    let empty = Empty::new(error).icon(&MAIL_OPEN).child(close).build(look);
    still(
        col()
            .key("conversation-failed")
            .w_full()
            .h_full()
            .center()
            .child(empty),
    )
}
