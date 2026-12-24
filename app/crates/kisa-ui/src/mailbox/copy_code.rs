//! The button that copies a conversation's one-time code, at the start of its row.

use super::actions::copy_one_time_code;
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{ThreadKey, ThreadSummary};
use kisa_kit::icons::{self, lucide::CHECK, lucide::COPY};
use kisa_kit::motion::secs;
use kisa_kit::{Look, font};
use rune::{Color, El, Icon, LiveRegion, Tx, col, el, text};
use std::time::Duration;

pub(super) const WIDTH: f32 = 88.0;
/// How long the button says that it copied.
const SHOWN: Duration = Duration::from_secs(1);
const TRAVEL: f32 = 4.0;
const SHRUNK: f32 = 0.95;

/// Which row's button says "Copied". The number tells a later copy from an earlier one's timer.
#[derive(Default)]
pub(super) struct Copied {
    row: Option<ThreadKey>,
    count: u64,
}

pub(super) fn key(row_key: &str) -> String {
    format!("{row_key}-code")
}

pub(super) fn is_copied(ui: &Ui, row: &ThreadKey) -> bool {
    ui.main().mailbox.copied.row.as_ref() == Some(row)
}

pub(super) fn button(ui: &Ui, look: Look, thread: &ThreadSummary, row_key: &str, name: &str) -> El {
    let theme = look.theme;
    let thread_key = thread.key();
    let is_copied = is_copied(ui, &thread_key);
    let is_unread = thread.is_unread;
    let green = emerald(look);
    let face = el()
        .key(key(row_key))
        .w(WIDTH)
        .h_full()
        // The line at its end takes a point.
        .pr(1.0)
        .no_window_drag()
        .child(side(
            look,
            &COPY,
            "Copy code",
            theme.muted_foreground,
            !is_copied,
            -TRAVEL,
        ))
        .child(side(look, &CHECK, "Copied", green, is_copied, TRAVEL));
    let also = if is_unread { " and mark as read" } else { "" };
    rune_headless::Button::new(face)
        .label(format!("Copy one-time code for {name}{also}"))
        .on_press(move |ui: &mut Ui, tx: &mut Tx| {
            let copied = thread_key.clone();
            copy_one_time_code(ui, MAIN, thread_key.clone(), is_unread, |ui, worked, tx| {
                answered(ui, copied, worked, tx);
            });
            tx.live_only();
        })
        .build()
        .tab_index(-1)
        .focus_ring(2.0, -2.0, theme.ring)
        .help(format!("Copy latest one-time code{also}"))
}

fn answered(ui: &mut Ui, row: ThreadKey, worked: bool, tx: &mut Tx) {
    let copied = &mut ui.main_mut().mailbox.copied;
    copied.count += 1;
    copied.row = worked.then_some(row);
    if !worked {
        return;
    }
    let count = copied.count;
    tx.announce("Copied", LiveRegion::Polite);
    ui.after(MAIN, SHOWN, move |ui, _| {
        let copied = &mut ui.main_mut().mailbox.copied;
        if copied.count == count {
            copied.row = None;
        }
    });
}

/// `text-emerald-700 dark:text-emerald-400`.
fn emerald(look: Look) -> Color {
    let ink = rune::hex(look.theme.pick("#007a55", "#00d492"));
    ink.unwrap_or(look.theme.foreground)
}

/// One of the two faces, which give way to each other. `travel` is where it goes when it leaves.
fn side(
    look: Look,
    art: &'static Icon,
    words: &'static str,
    ink: Color,
    is_shown: bool,
    travel: f32,
) -> El {
    let curve = look.motion.css_transition(secs::DEFAULT);
    let moves = look.motion.full() && !is_shown;
    let face = col()
        .items_center()
        .justify_center()
        .w_full()
        .h_full()
        .gap(6.0)
        .child(icons::stroke(art, 16.0, 2.0).color(ink))
        .child(
            text(words)
                .font(font::medium(font::sized(11.0, font::leading::RELAXED)))
                .color(ink),
        );
    let shell = el()
        .key(words)
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .opacity(if is_shown { 1.0 } else { 0.0 })
        .offset(0.0, if moves { travel } else { 0.0 })
        .scale(if moves { SHRUNK } else { 1.0 })
        .opacity_motion(curve)
        .offset_motion(curve)
        .scale_motion(curve)
        .inert()
        .a11y_hidden();
    kisa_kit::island::island(shell, face)
}
