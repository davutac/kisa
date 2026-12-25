//! This module's scenes; see `crate::scenes`.

use super::query::Query;
use super::{bar, open, show_all};
use crate::hotkeys::{self, Command};
use crate::nav::{self, INBOX, Target};
use crate::scenes::Scene;
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{
    AiProvider, AiQuestionId, AiQuestionStep, AiSettings, KisaService, SearchField, SearchFilter,
    UserError,
};
use kisa_fake::{FakeKisaService, Method, Scenario};
use kisa_kit::ui::input::put_text;
use rune::Tx;

pub(crate) const SCENES: &[Scene] = &[
    Scene::new("search-empty", |ui, tx| {
        one_account(ui, tx);
        open(ui, tx);
    }),
    Scene::new("search-query", |ui, tx| {
        one_account(ui, tx);
        typed(ui, "from:jonas", tx);
    }),
    Scene::new("search-text", |ui, tx| typed(ui, "the", tx)),
    Scene::new("search-hint", |ui, tx| typed(ui, "subject:", tx)),
    Scene::new("search-days", |ui, tx| typed(ui, "after:", tx)),
    Scene::new("search-day", |ui, tx| {
        typed(ui, "from:jonas before:2026-3-1 the", tx);
        bar::take_filters(ui);
    }),
    Scene::new("search-words", |ui, tx| typed(ui, WORDS, tx)).scenario(Scenario::Populated),
    Scene::new("search-words-reading", read_words)
        .scenario(Scenario::Populated)
        .prepare(|fake| fake.hold(Method::ReadSearch)),
    Scene::new("search-words-read", read_words).scenario(Scenario::Populated),
    Scene::new("search-words-failed", read_words)
        .scenario(Scenario::Populated)
        .prepare(|fake| {
            let error =
                UserError::new("Codex could not answer. Check its login and model settings");
            fake.fail_until_restored(Method::ReadSearch, error);
        }),
    Scene::new("search-ask-consent", ask).scenario(Scenario::Populated),
    Scene::new("search-ask-reading", |ui, tx| {
        ask(ui, tx);
        let from = "Jonas Aalto".to_owned();
        let id = AiQuestionId(ui.main().search.turns);
        super::progressed(ui, id, AiQuestionStep::Reading { from }, tx);
    })
    .scenario(Scenario::Populated)
    .prepare(|fake| {
        allow_questions(fake);
        fake.hold(Method::AskMailbox);
    }),
    Scene::new("search-ask-answered", ask)
        .scenario(Scenario::Populated)
        .prepare(allow_questions),
    Scene::new("search-ask-failed", ask)
        .scenario(Scenario::Populated)
        .prepare(|fake| {
            allow_questions(fake);
            let error =
                UserError::new("Codex could not answer. Check its login and model settings");
            fake.fail_until_restored(Method::AskMailbox, error);
        }),
    Scene::new("search-nothing", |ui, tx| typed(ui, "zzzz", tx)),
    Scene::new("search-filters", |ui, tx| {
        show_all(ui, starred_from_jonas(), tx);
        open(ui, tx);
    }),
    Scene::new("search-results", |ui, tx| show_all(ui, text("the"), tx)),
    Scene::new("search-results-none", |ui, tx| {
        show_all(ui, text("zzzz"), tx)
    }),
    Scene::new("search-results-not-indexed", |ui, tx| {
        let mut query = text("before:2020 ");
        query.take_filters();
        show_all(ui, query, tx);
    })
    .prepare(crate::shell::scenes::account_states),
    Scene::new("search-results-short", |ui, tx| show_all(ui, text("z"), tx)),
    Scene::new("search-results-loading", |ui, tx| {
        show_all(ui, text("the"), tx);
    })
    .prepare(|fake| fake.hold(Method::SearchMail)),
    Scene::new("search-results-failed", |ui, tx| {
        show_all(ui, text("the"), tx);
    })
    .prepare(|fake| {
        let error = UserError::new("Could not search mail");
        fake.fail_until_restored(Method::SearchMail, error);
    }),
];

const WORDS: &str = "what Jonas wrote this year";

fn read_words(ui: &mut Ui, tx: &mut Tx) {
    typed(ui, WORDS, tx);
    ui.settle(tx);
    hotkeys::run(ui, MAIN, Command::SearchReadWords, tx);
}

fn ask(ui: &mut Ui, tx: &mut Tx) {
    typed(ui, "what did Jonas want changed?", tx);
    ui.settle(tx);
    hotkeys::run(ui, MAIN, Command::SearchAskMailbox, tx);
}

fn allow_questions(fake: &FakeKisaService) {
    let settings = AiSettings {
        active_provider: Some(AiProvider::Claude),
        may_read_mailbox: true,
        ..AiSettings::default()
    };
    fake.update_ai_settings(settings, Box::new(|_| {}));
}

/// The captures were taken with one account chosen.
fn one_account(ui: &mut Ui, tx: &mut Tx) {
    let account_id = ui.data.accounts.ids().first().cloned();
    let place = INBOX;
    nav::open(ui, Target { account_id, place }, tx);
}

fn typed(ui: &mut Ui, words: &str, tx: &mut Tx) {
    open(ui, tx);
    put_text(&mut ui.main_mut().search.bar.edit, words);
    bar::update(ui);
}

fn text(words: &str) -> Query {
    Query {
        text: words.to_owned(),
        ..Query::default()
    }
}

fn starred_from_jonas() -> Query {
    let filter = |field, value: &str| SearchFilter {
        field,
        value: value.to_owned(),
    };
    Query {
        filters: vec![
            filter(SearchField::From, "jonas@harborcoffee.example"),
            filter(SearchField::Is, "starred"),
        ],
        text: String::new(),
    }
}
