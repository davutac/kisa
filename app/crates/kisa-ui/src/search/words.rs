//! Searching in one's own words: a model makes filters of what was typed, and the bar shows them like
//! any others, to be changed or taken away.
//!
//! Only the words leave the computer, and only when the user asks for it.

use super::asking;
use super::bar;
use super::query::{Query, checked};
use crate::compose::ai_model;
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{AiSearch, AiSearchRequest, MAX_AI_SEARCH_LENGTH, Reply};

/// One word has nothing to read in it that the index would not find.
pub(super) const FEWEST_WORDS: usize = 2;

/// What became of the words in the bar.
#[derive(Default)]
pub(super) enum Reading {
    #[default]
    None,
    /// The model has them. An answer to another turn is not used.
    Asked {
        turn: u64,
        words: String,
    },
    Failed {
        words: String,
        error: String,
    },
    /// The bar holds what the model made of `typed`.
    Read {
        typed: Query,
        text: String,
    },
}

impl Reading {
    /// The text has changed: what was asked or said of another one is over. The words as they were
    /// typed stay, for as long as the bar is open.
    pub fn text_changed(&mut self, text: &str) {
        if let Self::Asked { words, .. } | Self::Failed { words, .. } = self
            && words != text
        {
            *self = Self::None;
        }
    }
}

/// What the bar offers for the words.
#[derive(Clone)]
pub(super) enum Offer {
    Read,
    Reading,
    ReadAgain { error: String },
    Restore { typed: String },
}

pub(super) fn offer(ui: &Ui, query: &Query) -> Option<Offer> {
    match &ui.main().search.bar.reading {
        Reading::Asked { .. } => Some(Offer::Reading),
        Reading::Failed { error, .. } => Some(Offer::ReadAgain {
            error: error.clone(),
        }),
        Reading::Read { typed, text } if *text == query.text => Some(Offer::Restore {
            typed: typed.text.trim().to_owned(),
        }),
        Reading::Read { .. } | Reading::None => can_read(ui).then_some(Offer::Read),
    }
}

/// Whether there are words to read and a model to do it.
pub(super) fn can_read(ui: &Ui) -> bool {
    let bar = &ui.main().search.bar;
    let is_settled = match &bar.reading {
        Reading::Asked { .. } => true,
        Reading::Read { text, .. } => *text == bar.edit.text,
        Reading::Failed { .. } | Reading::None => false,
    };
    let words = bar.edit.text.trim();
    super::is_open(ui)
        && !is_settled
        && asking::shown(&bar.asking).is_none()
        && bar.query().draft().is_none()
        && words.split_whitespace().nth(FEWEST_WORDS - 1).is_some()
        && words.encode_utf16().count() <= MAX_AI_SEARCH_LENGTH
        && ai_model::selection(&ui.data.ai).is_some()
}

pub(super) fn read(ui: &mut Ui) {
    if !can_read(ui) {
        return;
    }
    let model = ai_model::selection(&ui.data.ai);
    let state = &mut ui.main_mut().search;
    state.turns += 1;
    let turn = state.turns;
    let words = state.bar.edit.text.clone();
    state.bar.reading = Reading::Asked {
        turn,
        words: words.clone(),
    };
    let request = AiSearchRequest {
        model,
        words: words.trim().to_owned(),
    };
    ui.ask(
        MAIN,
        |service, done| service.read_search(request, done),
        move |ui, reply, tx| {
            let reading = &ui.main().search.bar.reading;
            if matches!(reading, Reading::Asked { turn: asked, .. } if *asked == turn) {
                answered(ui, words, reply);
            } else {
                tx.live_only();
            }
        },
    );
}

/// The filters already in the bar stay, and the search runs at once.
fn answered(ui: &mut Ui, words: String, reply: Reply<AiSearch>) {
    let bar = &mut ui.main_mut().search.bar;
    match reply {
        Ok(search) => {
            let typed = bar.query();
            let mut query = Query {
                filters: typed.filters.clone(),
                text: search.text.clone(),
            };
            for filter in search.filters.iter().filter_map(checked) {
                query.add(filter);
            }
            bar.set(query);
            bar.reading = Reading::Read {
                typed,
                text: search.text,
            };
        }
        Err(error) => {
            bar.reading = Reading::Failed {
                words,
                error: error.message().to_owned(),
            };
        }
    }
    bar::update(ui);
}

/// Back to the words as they were typed.
pub(super) fn restore(ui: &mut Ui) {
    let bar = &mut ui.main_mut().search.bar;
    if let Reading::Read { typed, .. } = std::mem::take(&mut bar.reading) {
        bar.set(typed);
        bar::update(ui);
    }
}
