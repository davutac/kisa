//! Where the main window is: its page, its scope (one account or all), and its mailbox or label.
//!
//! Every way to a place goes through here, whether a row, a shortcut or a step back, so each is
//! remembered alike and each closes what the old place had open. A scope or place that is chosen
//! applies at once. A page may have to wait: a composer keeps what was written before it goes, and
//! may stay after all (`compose::prepare_to_leave`).

mod history;
mod place;

pub use history::Direction;
pub use place::{Crumb, INBOX, Page, Target, crumbs, is_same_place, mailbox_name, place_name};

use crate::data::label_rows;
use crate::hotkeys::{self, Command, Layer};
use crate::ui::Ui;
use crate::windows::MAIN;
use crate::{compose, mailbox, reader, scheduled, search, settings, templates};
use history::{Entry, History};
use kisa_contracts::{AccountId, Mailbox, MailboxPlace};
use rune::Tx;

pub struct State {
    page: Page,
    /// `None` shows every account.
    account: Option<AccountId>,
    place: MailboxPlace,
    history: History,
    /// What closing each page returns to.
    before_compose: Option<Page>,
    before_scheduled: Option<Page>,
    before_templates: Option<Page>,
    /// Counts the pages asked for, so that a composer that takes its time to close does not take the
    /// user somewhere they no longer want to go.
    asked: u64,
}

impl Default for State {
    fn default() -> Self {
        Self {
            page: Page::Mailbox,
            account: None,
            place: INBOX,
            history: History::new(Entry::Mailbox(Target {
                account_id: None,
                place: INBOX,
            })),
            before_compose: None,
            before_scheduled: None,
            before_templates: None,
            asked: 0,
        }
    }
}

impl State {
    pub fn page(&self) -> Page {
        self.page
    }

    /// The account the scope is narrowed to.
    pub fn account(&self) -> Option<&AccountId> {
        self.account.as_ref()
    }

    pub fn place(&self) -> &MailboxPlace {
        &self.place
    }

    fn entry(&self) -> Entry {
        match self.page {
            Page::Mailbox => Entry::Mailbox(Target {
                account_id: self.account.clone(),
                place: self.place.clone(),
            }),
            Page::Scheduled => Entry::Scheduled(self.account.clone()),
            Page::Compose => Entry::Compose,
            Page::Templates => Entry::Templates,
        }
    }

    fn before(&mut self, page: Page) -> Option<&mut Option<Page>> {
        match page {
            Page::Mailbox => None,
            Page::Compose => Some(&mut self.before_compose),
            Page::Scheduled => Some(&mut self.before_scheduled),
            Page::Templates => Some(&mut self.before_templates),
        }
    }
}

// ---------------------------------------------------------------- Reading

pub fn page(ui: &Ui) -> Page {
    ui.main().nav.page
}

/// The accounts whose mail is in scope.
pub fn scope(ui: &Ui) -> Vec<AccountId> {
    let selected = ui.main().nav.account();
    let known = selected.filter(|account_id| ui.data.accounts.contains(account_id));
    ui.data.accounts.scope(known)
}

/// Whether the mailbox on screen is this one. While another page shows, none is.
pub fn is_current(ui: &Ui, target: &Target) -> bool {
    let nav = &ui.main().nav;
    nav.page == Page::Mailbox
        && nav.account == target.account_id
        && is_same_place(&nav.place, &target.place)
}

/// Scheduled is offered while something is scheduled, and while it is open.
pub fn shows_scheduled(ui: &Ui) -> bool {
    page(ui) == Page::Scheduled || ui.data.scheduled.has_scheduled_mail()
}

pub fn can_compose(ui: &Ui) -> bool {
    !ui.data.accounts.is_empty()
}

pub fn can_step(ui: &Ui, direction: Direction) -> bool {
    find_step(ui, direction).is_some()
}

fn find_step(ui: &Ui, direction: Direction) -> Option<usize> {
    let nav = &ui.main().nav;
    nav.history
        .step(direction, &nav.entry(), |entry| is_available(ui, entry))
}

fn is_available(ui: &Ui, entry: &Entry) -> bool {
    let is_connected = |account: &Option<AccountId>| {
        account
            .as_ref()
            .is_none_or(|account_id| ui.data.accounts.contains(account_id))
    };
    match entry {
        Entry::Compose | Entry::Templates => true,
        Entry::Scheduled(account) => {
            ui.data.scheduled.has_scheduled_mail() && is_connected(account)
        }
        Entry::Mailbox(target) => is_connected(&target.account_id) && !is_label_missing(ui, target),
    }
}

fn is_label_missing(ui: &Ui, target: &Target) -> bool {
    let MailboxPlace::Label(label) = &target.place else {
        return false;
    };
    let accounts = ui.data.accounts.scope(target.account_id.as_ref());
    label_rows::is_missing(&ui.data.labels, label, &accounts)
}

// ---------------------------------------------------------------- Mailboxes and scopes

/// An account's Inbox, or everybody's. Choosing the one on screen reads it again; choosing the one a
/// conversation lies over goes back to its list. While search results show, only the scope changes
/// and the search stays.
pub fn open_account(ui: &mut Ui, account_id: Option<AccountId>, tx: &mut Tx) {
    let target = Target {
        account_id,
        place: INBOX,
    };
    let is_searching = search::shows_results(ui);
    if is_current(ui, &target) {
        if ui.main().reader.is_some() {
            reader::close(ui, MAIN, tx);
            return;
        }
        if !is_searching {
            mailbox::reload(ui, tx);
            return;
        }
    }
    let place = if is_searching {
        ui.main().nav.place.clone()
    } else {
        INBOX
    };
    set_scope(ui, target.account_id, place, tx);
    show_page(ui, Page::Mailbox, tx);
}

/// The Inbox of the scope as it is. Leaves search results.
pub fn open_inbox(ui: &mut Ui, tx: &mut Tx) {
    let selected = ui.main().nav.account.clone();
    let account_id = selected.filter(|account_id| ui.data.accounts.contains(account_id));
    if search::shows_results(ui) {
        search::exit(ui, tx);
        set_scope(ui, account_id, INBOX, tx);
        show_page(ui, Page::Mailbox, tx);
    } else {
        open_account(ui, account_id, tx);
    }
}

pub fn open(ui: &mut Ui, target: Target, tx: &mut Tx) {
    set_scope(ui, target.account_id, target.place, tx);
    show_page(ui, Page::Mailbox, tx);
}

/// What a sidebar row does: opens its place, or, if that is on screen, returns to the same scope's
/// Inbox.
pub fn toggle(ui: &mut Ui, target: Target, tx: &mut Tx) {
    let place = if is_current(ui, &target) {
        INBOX
    } else {
        target.place
    };
    let account_id = target.account_id;
    open(ui, Target { account_id, place }, tx);
}

/// [`toggle`] in the scope on screen, for the mailbox shortcuts.
pub fn toggle_mailbox(ui: &mut Ui, mailbox: Mailbox, tx: &mut Tx) {
    let target = Target {
        account_id: ui.main().nav.account.clone(),
        place: MailboxPlace::System(mailbox),
    };
    toggle(ui, target, tx);
}

/// All accounts first, then each in the sidebar's order, and around.
pub fn move_account(ui: &mut Ui, direction: Direction, tx: &mut Tx) {
    let mut scopes: Vec<Option<AccountId>> = vec![None];
    scopes.extend(ui.data.accounts.ids().into_iter().map(Some));
    let current = scopes
        .iter()
        .position(|scope| *scope == ui.main().nav.account)
        .unwrap_or(0);
    let step = match direction {
        Direction::Back => scopes.len() - 1,
        Direction::Forward => 1,
    };
    let next = scopes.swap_remove((current + step) % scopes.len());
    open_account(ui, next, tx);
}

/// Shows only unread mail, or all of it, and the mailbox if another page is open.
pub fn set_unread_only(ui: &mut Ui, unread_only: bool, tx: &mut Tx) {
    ui.prefs.set_unread_only(unread_only);
    mailbox::scope_changed(ui, tx);
    show_page(ui, Page::Mailbox, tx);
}

/// Narrows the scope and keeps the page and place, as a notification about one account does.
pub fn select_account(ui: &mut Ui, account_id: Option<AccountId>, tx: &mut Tx) {
    let place = ui.main().nav.place.clone();
    set_scope(ui, account_id, place, tx);
    record(ui);
}

/// Every change of what the list holds closes the conversation over it and clears the selection:
/// neither would be in the new list.
fn set_scope(ui: &mut Ui, account_id: Option<AccountId>, place: MailboxPlace, tx: &mut Tx) {
    let nav = &mut ui.main_mut().nav;
    let is_new_account = nav.account != account_id;
    nav.account = account_id;
    if !is_same_place(&nav.place, &place) {
        nav.place = place;
    }
    mailbox::scope_changed(ui, tx);
    if is_new_account {
        scheduled::scope_changed(ui, tx);
    }
}

// ---------------------------------------------------------------- Pages

/// What the New email, Scheduled and Templates buttons do: open the page, or, if it is on screen,
/// return to what it was opened over.
pub fn toggle_page(ui: &mut Ui, target: Page, tx: &mut Tx) {
    let nav = &mut ui.main_mut().nav;
    let current = nav.page;
    if current == target {
        close_page(ui, tx);
        return;
    }
    // A new email is a passing page: closing the next one must not open a blank email.
    let previous = if current == Page::Compose {
        nav.before_compose
    } else {
        Some(current)
    };
    if let Some(before) = nav.before(target) {
        *before = previous.filter(|previous| *previous != target);
    }
    show_page(ui, target, tx);
}

/// Returns to what the page on screen was opened over.
pub fn close_page(ui: &mut Ui, tx: &mut Tx) {
    let nav = &mut ui.main_mut().nav;
    let current = nav.page;
    let previous = nav.before(current).and_then(|before| *before);
    show_page(ui, previous.unwrap_or_default(), tx);
}

/// Goes to a page once the one on screen lets go of it.
pub fn show_page(ui: &mut Ui, target: Page, tx: &mut Tx) {
    let nav = &mut ui.main_mut().nav;
    nav.asked += 1;
    let asked = nav.asked;
    if nav.page == target {
        record(ui);
        return;
    }
    let answered = move |ui: &mut Ui, may_leave: bool, tx: &mut Tx| {
        // A newer wish has taken over. It asks the composer itself.
        if ui.main().nav.asked != asked {
            return;
        }
        if may_leave {
            arrive(ui, target, tx);
        }
        record(ui);
    };
    if page(ui) == Page::Templates {
        templates::prepare_to_leave(ui, tx, answered);
    } else {
        compose::prepare_to_leave(ui, tx, answered);
    }
}

fn arrive(ui: &mut Ui, target: Page, tx: &mut Tx) {
    let left = std::mem::replace(&mut ui.main_mut().nav.page, target);
    match left {
        Page::Compose => compose::closed(ui, tx),
        Page::Scheduled => scheduled::closed(ui, tx),
        Page::Templates => templates::closed(ui, tx),
        Page::Mailbox => search::exit(ui, tx),
    }
    match target {
        Page::Compose => compose::opened(ui, tx),
        Page::Scheduled => scheduled::opened(ui, tx),
        Page::Templates => templates::opened(ui, tx),
        Page::Mailbox => {}
    }
}

// ---------------------------------------------------------------- From outside

/// Where the menu of the menu bar icon leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    /// Everybody's Inbox.
    Inbox,
    NewEmail,
    Settings,
}

/// Goes where a shortcut outside the window leads. Unlike a button of the window it does not close
/// what is already on screen. A dialog with a question or unfinished work is not passed over: the
/// user finds that instead.
pub fn come_to(ui: &mut Ui, shortcut: Shortcut, tx: &mut Tx) {
    if hotkeys::top_layer(ui, MAIN) == Some(Layer::Blocking) {
        return;
    }
    search::close(ui);
    if shortcut == Shortcut::Settings {
        settings::open(ui, None, tx);
        return;
    }
    settings::close(ui, tx);
    match shortcut {
        Shortcut::NewEmail if page(ui) != Page::Compose && can_compose(ui) => {
            toggle_page(ui, Page::Compose, tx);
        }
        Shortcut::Inbox => {
            search::exit(ui, tx);
            let target = Target {
                account_id: None,
                place: INBOX,
            };
            open(ui, target, tx);
        }
        Shortcut::NewEmail | Shortcut::Settings => {}
    }
}

// ---------------------------------------------------------------- History

fn record(ui: &mut Ui) {
    let nav = &mut ui.main_mut().nav;
    let entry = nav.entry();
    nav.history.record(entry);
}

/// The scope changes only if the place needs another one, since that closes the conversation: going
/// back from Templates to the mailbox underneath keeps it.
pub fn step(ui: &mut Ui, direction: Direction, tx: &mut Tx) {
    let Some(at) = find_step(ui, direction) else {
        return;
    };
    let nav = &mut ui.main_mut().nav;
    let entry = nav.history.go(at);
    let (account_id, place) = match &entry {
        Entry::Mailbox(target) => (target.account_id.clone(), target.place.clone()),
        Entry::Scheduled(account_id) => (account_id.clone(), nav.place.clone()),
        Entry::Compose | Entry::Templates => (nav.account.clone(), nav.place.clone()),
    };
    if account_id != nav.account || !is_same_place(&place, &nav.place) {
        set_scope(ui, account_id, place, tx);
    }
    show_page(ui, entry.page(), tx);
}

// ---------------------------------------------------------------- When data changes

/// An account that is gone cannot stay the scope: its empty list would read as an empty inbox.
pub(crate) fn accounts_changed(ui: &mut Ui, tx: &mut Tx) {
    let is_gone = ui
        .main()
        .nav
        .account()
        .is_some_and(|account_id| !ui.data.accounts.contains(account_id));
    if is_gone {
        select_account(ui, None, tx);
    }
    labels_changed(ui, tx);
}

/// A label that was renamed or deleted, or that a new scope has none of, gives way to the Inbox.
pub(crate) fn labels_changed(ui: &mut Ui, tx: &mut Tx) {
    let nav = &ui.main().nav;
    let target = Target {
        account_id: nav.account.clone(),
        place: nav.place.clone(),
    };
    if is_label_missing(ui, &target) {
        set_scope(ui, target.account_id, INBOX, tx);
        record(ui);
    }
}

// ---------------------------------------------------------------- Commands

pub(crate) fn enabled(ui: &Ui, command: Command) -> bool {
    match command {
        Command::AppComposeMessage | Command::AppNextAccount | Command::AppPreviousAccount => {
            can_compose(ui)
        }
        Command::AppNavigateBack => can_step(ui, Direction::Back),
        Command::AppNavigateForward => can_step(ui, Direction::Forward),
        Command::AppOpenScheduled => shows_scheduled(ui),
        command => account_of(command).is_none_or(|at| at < ui.data.accounts.all().len()),
    }
}

pub(crate) fn run(ui: &mut Ui, command: Command, tx: &mut Tx) {
    match command {
        Command::AppComposeMessage => toggle_page(ui, Page::Compose, tx),
        Command::AppOpenScheduled => toggle_page(ui, Page::Scheduled, tx),
        Command::AppOpenTemplates => toggle_page(ui, Page::Templates, tx),
        Command::AppOpenInbox => open_inbox(ui, tx),
        Command::AppOpenAllAccounts => open_account(ui, None, tx),
        Command::AppNextAccount => move_account(ui, Direction::Forward, tx),
        Command::AppPreviousAccount => move_account(ui, Direction::Back, tx),
        Command::AppNavigateBack => step(ui, Direction::Back, tx),
        Command::AppNavigateForward => step(ui, Direction::Forward, tx),
        Command::AppToggleSent => toggle_mailbox(ui, Mailbox::Sent, tx),
        Command::AppToggleSpam => toggle_mailbox(ui, Mailbox::Spam, tx),
        Command::AppToggleStarred => toggle_mailbox(ui, Mailbox::Starred, tx),
        Command::AppToggleTrash => toggle_mailbox(ui, Mailbox::Trash, tx),
        Command::AppToggleUnread => {
            let unread_only = !ui.prefs.unread_only();
            set_unread_only(ui, unread_only, tx);
        }
        command => {
            let account = account_of(command).and_then(|at| ui.data.accounts.all().get(at));
            if let Some(account_id) = account.map(|account| account.account_id.clone()) {
                open_account(ui, Some(account_id), tx);
            }
        }
    }
}

/// Which account in the sidebar's order a numbered command opens.
fn account_of(command: Command) -> Option<usize> {
    crate::hotkeys::OPEN_ACCOUNT
        .iter()
        .position(|numbered| *numbered == command)
}
