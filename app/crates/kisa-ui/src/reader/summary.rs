//! What AI has to say about the conversation, in the form it chose: the button at the end of the labels, and the row that
//! opens under them once there is an answer.
//!
//! Mail a stranger wrote may speak through a summary, so it is drawn as it is and nothing in it can be
//! pressed.

use super::commands;
use crate::data::summaries::{self, Summary};
use crate::hotkeys::Command;
use crate::labels::{Model, model};
use crate::shell::tip::conversation_tip;
use crate::ui::Ui;
use crate::windows::WindowId;
use kisa_contracts::{AiSummaryLine, MailThread, ThreadKey};
use kisa_kit::collapse::unfold;
use kisa_kit::icons::lucide::{TEXT_QUOTE, X};
use kisa_kit::spinner::spinner;
use kisa_kit::ui::ai::{AiLight, AiShape, ai_light};
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::{Look, font};
use rune::{El, LiveRegion, Tx, col, el, row, text};

const BUTTON: &str = "conversation-summarize";
/// Longer lines are hard to read.
const WIDEST: f32 = 720.0;

/// What the button and its command do now.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Next {
    Ask,
    /// There is one already, of the conversation as it is and as the user wants it.
    Show,
    Hide,
}

fn key_of(thread: &MailThread) -> ThreadKey {
    ThreadKey {
        account_id: thread.account_id.clone(),
        thread_id: thread.thread_id.clone(),
    }
}

/// `None` while it is being asked for, and when there is nothing to ask or no model to do it.
pub(super) fn next(ui: &Ui, thread: &MailThread) -> Option<Next> {
    let (key, summaries) = (key_of(thread), &ui.data.summaries);
    if summaries.is_asking(&key) {
        return None;
    }
    let is_current = |summary: &Summary| summary.is_current(thread) && summary.is_as_instructed(ui);
    if summaries.get(&key).is_some_and(is_current) {
        return Some(if summaries.is_shown(&key) {
            Next::Hide
        } else {
            Next::Show
        });
    }
    let can_ask = !thread.messages.is_empty() && matches!(model(ui), Model::Ready(_));
    can_ask.then_some(Next::Ask)
}

pub(super) fn run(ui: &mut Ui, win: WindowId) {
    let Some(thread) = ui.reader(win).and_then(|reader| reader.thread()) else {
        return;
    };
    match next(ui, thread) {
        Some(Next::Ask) => {
            let thread = thread.clone();
            summaries::ask(ui, win, &thread);
        }
        Some(next) => {
            let key = key_of(thread);
            summaries::show(ui, &key, next == Next::Show);
        }
        None => {}
    }
}

/// `None` where there is nothing to summarize.
pub(super) fn button(
    ui: &Ui,
    win: WindowId,
    look: Look,
    thread: &MailThread,
    layer: &mut Vec<El>,
) -> Option<El> {
    if thread.messages.is_empty() {
        return None;
    }
    let (key, summaries) = (key_of(thread), &ui.data.summaries);
    let is_running = summaries.is_asking(&key);
    let next = next(ui, thread);
    let label = match next {
        _ if is_running => "Summarizing…",
        Some(Next::Hide) => "Hide summary",
        _ if summaries.is_shown(&key) => "Update summary",
        _ => "Summarize",
    };
    let words = match (next, model(ui)) {
        _ if is_running => "Summarizing…".to_owned(),
        (Some(Next::Hide | Next::Show), _) => label.to_owned(),
        (_, Model::Ready(model)) => format!("Summarize with AI · {model}"),
        (_, model) => model.label().to_owned(),
    };
    let button = Button::new(BUTTON)
        .variant(Variant::Ai)
        .size(Size::Sm)
        .corners([12.0; 4])
        .label(label)
        .disabled(next.is_none())
        .working(is_running)
        .focusable_when_disabled()
        .on_press(move |ui: &mut Ui, tx: &mut Tx| {
            commands::run(ui, win, Command::ThreadSummarize, tx);
        });
    let button = if is_running {
        button.start(spinner(look, 12.0).color(look.theme.foreground))
    } else {
        button.icon(&TEXT_QUOTE)
    };
    let command = next.is_some().then_some(Command::ThreadSummarize);
    let button = button.build(look);
    Some(conversation_tip(
        ui, win, look, layer, BUTTON, button, &words, command,
    ))
}

/// The place of the summary, which is there always.
pub(super) fn place(ui: &Ui, win: WindowId, look: Look, thread: &MailThread) -> El {
    let (key, summaries) = (key_of(thread), &ui.data.summaries);
    let summary = summaries.get(&key).filter(|_| summaries.is_shown(&key));
    // The line under it goes with it.
    let row = summary.map(|summary| {
        col()
            .items_stretch()
            .pb(1.0)
            .child(card(ui, win, look, thread, summary))
    });
    unfold(look, "summary-place", row)
}

fn card(ui: &Ui, win: WindowId, look: Look, thread: &MailThread, summary: &Summary) -> El {
    let theme = look.theme;
    let light = if ui.data.summaries.is_asking(&key_of(thread)) {
        AiLight::Working
    } else {
        AiLight::Resting
    };
    // The light runs one point above the part it is around, where the place would cut it off.
    let light = el()
        .pin(Some(0.0), Some(1.0), Some(0.0), Some(0.0))
        .inert()
        .a11y_hidden()
        .child(ai_light(look, AiShape::Part, light));
    let said = &summary.said;
    let notes = [
        (!summary.is_current(thread)).then_some("The conversation has changed since."),
        (!summary.is_as_instructed(ui)).then_some("Your summary instructions have changed since."),
        said.is_partial
            .then_some("Based on part of the conversation."),
    ];
    let notes = notes.into_iter().flatten().map(|note| {
        text(note)
            .font(font::XS)
            .color(theme.muted_foreground)
            .wrap()
    });
    let hide = Button::icon_only("summary-hide", "Hide summary", &X)
        .size(Size::IconXs)
        .ink(theme.muted_foreground)
        .on_press(move |ui: &mut Ui, _: &mut Tx| {
            let key = ui.reader(win).map(|reader| reader.key().clone());
            if let Some(key) = key {
                summaries::show(ui, &key, false);
            }
        })
        .build(look);
    let words = col()
        .items_stretch()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .max_w(WIDEST)
        .gap(8.0)
        .children(said.lines.iter().map(|it| line(look, it)))
        .children(notes);
    row()
        .role("region")
        .label("Summary")
        .live_region(LiveRegion::Polite)
        .items_start()
        .justify_between()
        .gap(12.0)
        .padding(16.0)
        .fill(theme.card)
        .child(light)
        .child(words)
        .child(hide)
}

fn line(look: Look, line: &AiSummaryLine) -> El {
    let theme = look.theme;
    let words = |words: &str| {
        text(words.to_owned())
            .font(font::SM)
            .color(theme.foreground)
            .wrap()
            .selectable(true)
    };
    match line {
        AiSummaryLine::Heading(heading) => words(heading).font(font::medium(font::SM)),
        AiSummaryLine::Paragraph(paragraph) => words(paragraph),
        AiSummaryLine::Point(point) => {
            let dot = text("•")
                .font(font::SM)
                .color(theme.muted_foreground)
                .a11y_hidden();
            let point = words(point).grow(1.0).shrink().flex_basis(0.0).min_w(0.0);
            row().items_start().gap(8.0).child(dot).child(point)
        }
    }
}
