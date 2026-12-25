//! Asking the mailbox a question: a model searches and reads the mail, and the bar shows its answer
//! over the conversations it rests on.
//!
//! The answer is a text a stranger's mail may speak through, so it is drawn as it is and nothing in
//! it can be pressed. There is one question at a time, and it ends with the bar or with its words.

use super::bar::{self, FIELD};
use super::words::{FEWEST_WORDS, Reading};
use crate::compose::ai_model;
use crate::data;
use crate::nav;
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{
    AiAnswer, AiProvider, AiQuestion, AiQuestionId, AiQuestionStep, AiSettings,
    MAX_AI_QUESTION_LENGTH, Reply, ThreadSummary,
};
use kisa_kit::spinner::spinner;
use kisa_kit::ui::confirm::Question;
use kisa_kit::{Look, font};
use rune::{El, Tx, col, row, text};
use std::rc::Rc;

/// What became of the question in the bar.
#[derive(Default)]
pub(super) enum Asking {
    #[default]
    None,
    Asked {
        id: AiQuestionId,
        question: String,
        step: AiQuestionStep,
    },
    Failed {
        question: String,
        error: String,
    },
    Answered(Rc<Answered>),
}

pub(super) struct Answered {
    question: String,
    text: String,
    sources: Vec<Rc<ThreadSummary>>,
}

/// What the bar offers for a question.
#[derive(Clone)]
pub(super) enum Offer {
    Ask,
    AskAgain { error: String },
}

/// What takes the place of the search while there is a question.
pub(super) enum Shown {
    Asked,
    Answered(Rc<Answered>),
}

impl Answered {
    pub fn sources(&self) -> &[Rc<ThreadSummary>] {
        &self.sources
    }
}

pub(super) fn offer(ui: &Ui) -> Option<Offer> {
    if !can_ask(ui) {
        return None;
    }
    Some(match &ui.main().search.bar.asking {
        Asking::Failed { error, .. } => Offer::AskAgain {
            error: error.clone(),
        },
        _ => Offer::Ask,
    })
}

pub(super) fn shown(asking: &Asking) -> Option<Shown> {
    match asking {
        Asking::Asked { .. } => Some(Shown::Asked),
        Asking::Answered(answered) => Some(Shown::Answered(answered.clone())),
        Asking::None | Asking::Failed { .. } => None,
    }
}

/// Whether there is a question and a model to answer it. Filters belong to a search: the model makes
/// its own.
pub(super) fn can_ask(ui: &Ui) -> bool {
    let bar = &ui.main().search.bar;
    let query = bar.query();
    let words = query.text.trim();
    super::is_open(ui)
        && shown(&bar.asking).is_none()
        && query.filters.is_empty()
        && query.draft().is_none()
        && words.split_whitespace().nth(FEWEST_WORDS - 1).is_some()
        && words.encode_utf16().count() <= MAX_AI_QUESTION_LENGTH
        && ai_model::selection(&ui.data.ai).is_some()
}

/// Asks, once the user has agreed that a model reads their mail. That is asked the first time only.
pub(super) fn ask(ui: &mut Ui) {
    if !can_ask(ui) {
        return;
    }
    let Some(settings) = ui.data.ai.settings() else {
        return;
    };
    if settings.may_read_mailbox {
        send(ui);
        return;
    }
    let provider = match settings.active_provider {
        Some(AiProvider::Claude) => "Claude",
        Some(AiProvider::Opencode) => "the provider you chose in OpenCode",
        Some(AiProvider::Codex) | None => "Codex",
    };
    let question = Question::new("Let AI read your mail?")
        .description(format!(
            "To answer a question, the AI model searches your mail and opens the conversations it \
             picks. What it finds and reads is sent to {provider}. It cannot send, change or delete \
             anything. You can turn this off in Settings, under AI writing."
        ))
        .confirm_label("Allow")
        .cancel_label("Not now")
        .on_answer(|ui: &mut Ui, yes, tx| {
            if yes {
                allow(ui);
            } else {
                tx.focus(FIELD, false);
            }
        });
    ui.window_mut(MAIN).confirms.ask(question);
}

fn allow(ui: &mut Ui) {
    let Some(settings) = ui.data.ai.settings() else {
        return;
    };
    let settings = AiSettings {
        may_read_mailbox: true,
        ..settings.clone()
    };
    data::ai::save_settings(ui, MAIN, settings, |ui, refusal, tx| match refusal {
        Some(message) => ui.show_error(MAIN, message, tx),
        None => {
            tx.focus(FIELD, false);
            let is_allowed = |settings: &AiSettings| settings.may_read_mailbox;
            if can_ask(ui) && ui.data.ai.settings().is_some_and(is_allowed) {
                send(ui);
            }
        }
    });
}

fn send(ui: &mut Ui) {
    let model = ai_model::selection(&ui.data.ai);
    let account_ids = nav::scope(ui);
    let state = &mut ui.main_mut().search;
    state.turns += 1;
    let id = AiQuestionId(state.turns);
    let question = state.bar.edit.text.clone();
    state.bar.lit = None;
    state.bar.reading = Reading::None;
    state.bar.asking = Asking::Asked {
        id,
        question: question.clone(),
        step: AiQuestionStep::Searching,
    };
    let request = AiQuestion {
        account_ids,
        id,
        model,
        question: question.trim().to_owned(),
    };
    ui.ask(
        MAIN,
        |service, done| service.ask_mailbox(request, done),
        move |ui, reply, tx| {
            if asked(ui) == Some(id) {
                answered(ui, question, reply);
            } else {
                tx.live_only();
            }
        },
    );
}

fn asked(ui: &Ui) -> Option<AiQuestionId> {
    match &ui.main().search.bar.asking {
        Asking::Asked { id, .. } => Some(*id),
        _ => None,
    }
}

fn answered(ui: &mut Ui, question: String, reply: Reply<AiAnswer>) {
    let bar = &mut ui.main_mut().search.bar;
    bar.lit = None;
    bar.asking = match reply {
        Ok(answer) => Asking::Answered(Rc::new(Answered {
            question,
            text: answer.text,
            sources: answer.sources.into_iter().map(Rc::new).collect(),
        })),
        Err(error) => Asking::Failed {
            question,
            error: error.message().to_owned(),
        },
    };
}

/// What the model does now.
pub(crate) fn progressed(ui: &mut Ui, of: AiQuestionId, now: AiQuestionStep, tx: &mut Tx) {
    match &mut ui.main_mut().search.bar.asking {
        Asking::Asked { id, step, .. } if *id == of => *step = now,
        _ => tx.live_only(),
    }
}

/// Back to the search. A question that is still open is stopped.
pub(super) fn leave(ui: &mut Ui) {
    let stopped = asked(ui);
    let bar = &mut ui.main_mut().search.bar;
    bar.asking = Asking::None;
    bar.lit = None;
    if let Some(id) = stopped {
        ui.ask(
            MAIN,
            |service, done| service.stop_question(id, done),
            |_, _, tx| tx.live_only(),
        );
    }
}

/// The text has changed: what was asked with other words is over.
pub(super) fn text_changed(ui: &mut Ui) {
    let bar = &ui.main().search.bar;
    let question = match &bar.asking {
        Asking::None => return,
        Asking::Asked { question, .. } | Asking::Failed { question, .. } => question,
        Asking::Answered(answered) => &answered.question,
    };
    if *question != bar.edit.text {
        leave(ui);
    }
}

/// Keeps the answer while one of its conversations is read, for the next time the bar opens.
pub(super) fn keep(ui: &mut Ui) {
    let state = &mut ui.main_mut().search;
    if let Asking::Answered(answered) = &state.bar.asking {
        state.kept = Some(answered.clone());
    }
}

/// Shows the kept answer again, once. One that rests on mail of an account that is gone is dropped.
pub(super) fn bring_back(ui: &mut Ui) {
    let Some(kept) = ui.main_mut().search.kept.take() else {
        return;
    };
    let accounts = ui.data.accounts.ids();
    let is_current = |source: &Rc<ThreadSummary>| accounts.contains(&source.account_id);
    if kept.sources.iter().all(is_current) {
        let bar = &mut ui.main_mut().search.bar;
        bar.set(super::query::Query {
            text: kept.question.clone(),
            ..Default::default()
        });
        bar.asking = Asking::Answered(kept);
        bar::update(ui);
    }
}

// ---------------------------------------------------------------- Drawing

/// What the model does, or what it says, over the list: a list holds only what can be chosen.
pub(super) fn view(look: Look, asking: &Asking) -> Option<El> {
    let theme = look.theme;
    let words = |words: &str| text(words.to_owned()).font(font::SM);
    let line = match asking {
        Asking::Asked { step, .. } => {
            let does = match step {
                AiQuestionStep::Searching => "Searching your mail…".to_owned(),
                AiQuestionStep::Reading { from } => format!("Reading {from}…"),
            };
            row()
                .items_center()
                .gap(12.0)
                .child(spinner(look, 16.0))
                .child(
                    words(&does)
                        .color(theme.muted_foreground)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                )
        }
        Asking::Answered(answered) => col()
            .items_stretch()
            .child(words(&answered.text).color(theme.foreground).wrap()),
        Asking::None | Asking::Failed { .. } => return None,
    };
    Some(
        line.key("search-answer")
            .role("status")
            .px(16.0)
            .pt(4.0)
            .pb(10.0),
    )
}
