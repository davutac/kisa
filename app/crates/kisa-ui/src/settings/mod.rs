//! The settings dialog. It lies over whatever page is on screen.
//!
//! - [`frame`], [`nav`]: the dialog, its search and its tabs
//! - [`search`], [`target`]: what a search finds, and the row it leads to
//! - [`general`], [`shortcuts`], [`ai`], [`styles`], [`data`], [`account`]: the pages
//!
//! [`View`] is new with each opening. What must outlive a page or the dialog, such as a sender name
//! still to be saved, is in [`State`] beside it.

mod account;
mod ai;
mod data;
mod frame;
mod general;
mod nav;
mod rows;
#[cfg(feature = "scenes")]
pub(crate) mod scenes;
mod search;
mod shortcuts;
mod styles;
mod target;
#[cfg(test)]
mod tests;

pub(crate) use frame::dialog;
pub(crate) use styles::{ask_to_learn, learned_in_dialog, review as review_styles};

use crate::data::app_settings;
use crate::hotkeys::Command;
use crate::ui::Ui;
use kisa_contracts::{AccountId, ImportProgress};
use kisa_kit::scroll_fade::EdgeFades;
use kisa_kit::ui::command::CommandState;
use kisa_kit::ui::scroll_area::ScrollBar;
use rune::Tx;
use target::Setting;

/// The key of what scrolls on the page shown.
const SCROLLER: &str = "settings-page";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    General,
    Shortcuts,
    AiWriting,
    WritingStyle,
    Data,
    Account(AccountId),
}

impl Page {
    fn label(&self) -> &str {
        match self {
            Self::General => "General",
            Self::Shortcuts => "Shortcuts",
            Self::AiWriting => "AI writing",
            Self::WritingStyle => "Writing style",
            Self::Data => "Data",
            Self::Account(account_id) => account_id.as_str(),
        }
    }

    /// Tells its tab from the others.
    fn id(&self) -> String {
        match self {
            Self::General => "general".to_owned(),
            Self::Shortcuts => "shortcuts".to_owned(),
            Self::AiWriting => "ai".to_owned(),
            Self::WritingStyle => "style".to_owned(),
            Self::Data => "data".to_owned(),
            Self::Account(account_id) => format!("account:{}", account_id.as_str()),
        }
    }

    /// The page a tab stands for, if its account is still there.
    fn from_id(ui: &Ui, id: &str) -> Option<Self> {
        [
            Self::General,
            Self::Shortcuts,
            Self::AiWriting,
            Self::WritingStyle,
            Self::Data,
        ]
        .into_iter()
        .chain(ui.data.accounts.ids().into_iter().map(Self::Account))
        .find(|page| page.id() == id)
    }
}

#[derive(Default)]
pub struct State {
    pub(crate) is_open: bool,
    /// The page last shown, which the dialog opens at again. Only in memory, so that a disconnected
    /// account's address is not kept.
    pub(crate) page: Page,
    view: View,
    /// Counts the pages shown: an answer to a page before does not change the present one.
    visit: u64,
    names: account::name::Names,
}

impl State {
    pub fn is_open(&self) -> bool {
        self.is_open
    }
}

/// What the open dialog shows.
#[derive(Default)]
struct View {
    search: CommandState,
    /// The setting a search led to, lit until the focus leaves it.
    found: Option<Setting>,
    fades: EdgeFades,
    bar: ScrollBar,
    general: general::State,
    shortcuts: shortcuts::State,
    ai: ai::State,
    styles: styles::State,
    data: data::State,
    account: account::State,
}

fn state(ui: &mut Ui) -> &mut State {
    &mut ui.main_mut().settings
}

pub fn is_open(ui: &Ui) -> bool {
    ui.main().settings.is_open
}

/// The page to show. The page of an account that is gone gives way to General.
pub fn page(ui: &Ui) -> &Page {
    match &ui.main().settings.page {
        Page::Account(account_id) if !ui.data.accounts.contains(account_id) => &Page::General,
        page => page,
    }
}

/// Opens the dialog at a page, or at the one it showed last.
pub fn open(ui: &mut Ui, page: Option<Page>, tx: &mut Tx) {
    if is_open(ui) {
        if let Some(page) = page {
            choose(ui, page, tx);
        }
        return;
    }
    let state = state(ui);
    if let Some(page) = page {
        state.page = page;
    }
    state.is_open = true;
    state.view = View::default();
    app_settings::refresh_login_item(ui);
    arrived(ui);
    let tab = nav::tab_key(self::page(ui));
    tx.focus_when_shown(tab, tx.by_keys());
}

pub fn close(ui: &mut Ui, _tx: &mut Tx) {
    if !is_open(ui) {
        return;
    }
    left(ui);
    let state = state(ui);
    state.is_open = false;
    state.view = View::default();
}

/// Shows another page, from its top.
fn choose(ui: &mut Ui, page: Page, _tx: &mut Tx) {
    if self::page(ui) == &page {
        return;
    }
    left(ui);
    show(ui, page);
    arrived(ui);
}

/// Puts a page in place of the present one, as new.
fn show(ui: &mut Ui, page: Page) {
    let state = state(ui);
    state.page = page;
    let view = &mut state.view;
    view.found = None;
    view.fades = EdgeFades::default();
    view.bar = ScrollBar::default();
    view.general = general::State::default();
    view.ai = ai::State::default();
    view.styles = styles::State::default();
    view.data = data::State::default();
    view.account = account::State::default();
}

/// Goes where a search result leads.
fn go_to_found(ui: &mut Ui, page: &Page, setting: Option<Setting>, tx: &mut Tx) {
    choose(ui, page.clone(), tx);
    let view = &mut state(ui).view;
    view.search.clear();
    view.shortcuts = shortcuts::State::default();
    view.found = None;
    match setting {
        Some(setting) => target::go_to(ui, page, setting, tx),
        None => tx.focus_when_shown(nav::tab_key(page), tx.by_keys()),
    }
}

/// A page is on screen: reads what it shows and is not kept up to date otherwise.
fn arrived(ui: &mut Ui) {
    state(ui).visit += 1;
    match page(ui) {
        Page::AiWriting => ai::arrived(ui),
        Page::WritingStyle => styles::arrived(ui),
        Page::Data => data::arrived(ui),
        Page::Account(_) => account::arrived(ui),
        Page::General | Page::Shortcuts => {}
    }
}

/// The page goes: nothing typed on it is lost, and nothing it started is left open.
fn left(ui: &mut Ui) {
    account::left(ui);
    data::left(ui);
}

/// Whether the page that asked something is still the one on screen.
fn is_on_page(ui: &Ui, visit: u64) -> bool {
    is_open(ui) && ui.main().settings.visit == visit
}

/// Whether a dialog of a page lies over the settings, such as the import's, so that even their own
/// shortcuts pause.
pub(crate) fn is_blocking(ui: &Ui) -> bool {
    let view = &ui.main().settings.view;
    is_open(ui)
        && (view.shortcuts.is_editing()
            || view.ai.is_editing()
            || view.styles.is_editing()
            || view.data.is_importing()
            || view.account.is_editing())
}

/// The engine's list of accounts is new. Of one that is gone, nothing stays: neither its address nor
/// what was typed for it.
pub(crate) fn accounts_changed(ui: &mut Ui, tx: &mut Tx) {
    account::accounts_changed(ui);
    let Page::Account(account_id) = &ui.main().settings.page else {
        return;
    };
    if ui.data.accounts.contains(account_id) {
        return;
    }
    // What was typed there has nowhere to go, so the page is not left but dropped.
    show(ui, Page::General);
    if is_open(ui) {
        arrived(ui);
        tx.focus_when_shown(nav::tab_key(&Page::General), false);
    }
}

/// The import of a database goes on.
pub(crate) fn import_progressed(ui: &mut Ui, progress: ImportProgress, _tx: &mut Tx) {
    data::progressed(ui, progress);
}

/// `AppOpenSettings`, `AppOpenShortcuts` and `SettingsFocusSearch`.
pub(crate) fn enabled(ui: &Ui, command: Command) -> bool {
    match command {
        Command::SettingsFocusSearch => is_open(ui),
        _ => true,
    }
}

pub(crate) fn run(ui: &mut Ui, command: Command, tx: &mut Tx) {
    match command {
        Command::AppOpenSettings => open(ui, None, tx),
        Command::AppOpenShortcuts => {
            open(ui, Some(Page::Shortcuts), tx);
            // Opening the shortcuts directly starts a lookup.
            tx.focus_when_shown(shortcuts::FILTER, true);
        }
        _ => tx.focus(nav::SEARCH, true),
    }
}
