//! The menus that put labels on conversations and take them off.
//!
//! A label's id belongs to one account, so every row acts only on the conversations of its own.

use super::Request;
use crate::data::label_names::has;
use crate::hotkeys::Command;
use crate::mailbox::actions::{Action, LabelChange, act};
use crate::ui::Ui;
use crate::windows::WindowId;
use kisa_contracts::{AccountId, Label, ThreadKey, ThreadSummary};
use kisa_kit::icons::lucide::{PLUS, TAG, TAG_FILLED};
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::menu::{Entry, Menu, MenuItem, MenuState, MenuWidth};
use kisa_kit::ui::popup_list::ROW;
use kisa_kit::{Look, font};
use rune::{Align, El, Side, Tx, icon, row, text};
use std::rc::Rc;

/// The keys of the two buttons, for [`open_picker`].
pub const CONVERSATION_PICKER: &str = "conversation-labels-trigger";
pub const SELECTION_PICKER: &str = "selection-labels-trigger";

const CONVERSATION_MENU: &str = "conversation-labels";
const SELECTION_MENU: &str = "selection-labels";

/// The menu that was open last, by its key. A window never has two open.
#[derive(Default)]
pub(super) struct Picker {
    menu: String,
    state: MenuState,
}

impl Picker {
    fn of(&mut self, menu: &str) -> &mut MenuState {
        if self.menu != menu {
            menu.clone_into(&mut self.menu);
            self.state = MenuState::default();
        }
        &mut self.state
    }
}

/// Opens the label menu of the button keyed `anchor`, with the keyboard on its first row:
/// [`CONVERSATION_PICKER`] or [`SELECTION_PICKER`]. `threads` are those the button is for; its menu
/// is drawn, and acts, from what the view gives it.
pub fn open_picker(ui: &mut Ui, win: WindowId, threads: Vec<ThreadKey>, anchor: &str, tx: &mut Tx) {
    if threads.is_empty() {
        return;
    }
    let menu = anchor.strip_suffix("-trigger").unwrap_or(anchor);
    let first = accounts(&threads).into_iter().find_map(|account_id| {
        let label = ui.data.labels.of_user(account_id).next()?;
        Some(format!("{menu}-menu-{}", row_id(account_id, label)))
    });
    if menu == CONVERSATION_MENU {
        tx.scroll_into_view(super::conversation_row::ROW);
    }
    tx.focus_when_shown(first.unwrap_or_else(|| format!("{menu}-menu")), true);
    ui.window_mut(win).labels.picker.of(menu).open();
}

fn accounts(threads: &[ThreadKey]) -> Vec<&AccountId> {
    let mut accounts = Vec::new();
    for thread in threads {
        if !accounts.contains(&&thread.account_id) {
            accounts.push(&thread.account_id);
        }
    }
    accounts
}

fn row_id(account_id: &AccountId, label: &Label) -> String {
    format!("{account_id}:{}", label.id)
}

/// The open conversation's button and menu. `applied` are its labels as they are shown.
pub fn conversation_picker(
    ui: &Ui,
    win: WindowId,
    look: Look,
    thread: &ThreadKey,
    applied: &[String],
    layer: &mut Vec<El>,
) -> El {
    let account_id = &thread.account_id;
    let pending = ui.data.pending.label_ids(thread);
    let mut menu = Menu::new(CONVERSATION_MENU).width(MenuWidth::Points(224.0));
    let mut is_empty = true;
    for label in ui.data.labels.of_user(account_id) {
        is_empty = false;
        let is_applied = has(applied, &label.name);
        let (thread, change) = (thread.clone(), change(label, !is_applied));
        menu = menu.item(
            MenuItem::check(row_id(account_id, label), label.name.as_str(), is_applied)
                .start(tag(look, label))
                .disabled(pending.contains(&label.id))
                .on_select(move |ui: &mut Ui, tx| {
                    act(
                        ui,
                        win,
                        Action::SetLabel(change.clone()),
                        thread.clone(),
                        tx,
                    );
                }),
        );
    }
    let is_loaded = ui.data.labels.catalog(account_id).is_some();
    if is_empty {
        let words = if is_loaded {
            "No labels. This thread travels light."
        } else {
            "Consulting the label maker…"
        };
        menu = menu.entries([note(look, words)]);
    }
    if is_loaded {
        let thread = thread.clone();
        menu = menu.separator().item(
            MenuItem::new("create", "Create new label")
                .icon(&PLUS)
                .on_select(move |ui: &mut Ui, tx| create_for(ui, win, thread.clone(), tx)),
        );
    }
    let name = "Manage labels";
    let button = Button::icon_only(CONVERSATION_PICKER, name, &PLUS)
        .variant(Variant::Secondary)
        .size(Size::IconSm)
        .corners([12.0; 4]);
    let button = build(ui, win, look, menu, CONVERSATION_MENU, button, layer);
    crate::shell::tip::conversation_tip(
        ui,
        win,
        look,
        layer,
        CONVERSATION_PICKER,
        button,
        name,
        Some(Command::ThreadManageLabels),
    )
}

/// Creates a label and puts it on the conversation it was wanted for.
fn create_for(ui: &mut Ui, win: WindowId, thread: ThreadKey, tx: &mut Tx) {
    let request = Request {
        account_id: thread.account_id.clone(),
        label: None,
        on_saved: Some(Box::new(move |ui, label, tx| {
            act(ui, win, Action::SetLabel(change(label, true)), thread, tx);
        })),
    };
    super::dialog::open(ui, win, request, Some(CONVERSATION_PICKER), tx);
}

/// The selection bar's button and menu. `threads` are the ticked conversations as they are shown,
/// and may be of several accounts. While `disabled` the menu cannot be opened.
pub fn selection_picker(
    ui: &Ui,
    win: WindowId,
    look: Look,
    threads: &[ThreadSummary],
    disabled: bool,
    layer: &mut Vec<El>,
) -> El {
    let theme = look.theme;
    let is_open = !disabled
        && ui
            .window(win)
            .is_some_and(|window| window.labels.picker.is_open(SELECTION_MENU));
    let mut menu = Menu::new(SELECTION_MENU)
        .side(Side::Top)
        .align(Align::Center)
        .width(MenuWidth::Points(240.0));
    // Counting what thousands of conversations carry waits until somebody looks.
    if is_open {
        let groups = groups(ui, threads);
        if groups.iter().all(|group| group.labels.is_empty()) {
            let is_loading = groups
                .iter()
                .any(|group| ui.data.labels.catalog(&group.account_id).is_none());
            let words = if is_loading {
                "Loading labels…"
            } else {
                "No labels"
            };
            menu = menu.entries([note(look, words)]);
        } else {
            for (at, group) in groups.into_iter().enumerate() {
                if at > 0 {
                    menu = menu.separator();
                }
                menu = menu.entries(group.entries(win, look));
            }
        }
    }
    let button = Button::icon_only(SELECTION_PICKER, "Add or remove labels", &TAG)
        .size(Size::IconLg)
        .icon_size(14.0)
        .corners([16.0; 4])
        .ink(theme.foreground)
        .disabled(disabled);
    let button = build(ui, win, look, menu, SELECTION_MENU, button, layer);
    crate::hotkeys::help(ui, button, "Labels", Command::MailboxManageLabels, None)
}

/// A conversation with the labels it shows.
type Labelled = (ThreadKey, Vec<String>);

/// One account's part of a selection.
struct Group {
    account_id: AccountId,
    threads: Rc<[Labelled]>,
    /// The account's labels, and how many of the conversations have each.
    labels: Vec<(Label, usize)>,
}

fn groups(ui: &Ui, threads: &[ThreadSummary]) -> Vec<Group> {
    let mut accounts: Vec<(AccountId, Vec<Labelled>)> = Vec::new();
    for thread in threads {
        let entry = (thread.key(), thread.labels.clone());
        let known = accounts
            .iter_mut()
            .find(|(account_id, _)| *account_id == thread.account_id);
        match known {
            Some((_, threads)) => threads.push(entry),
            None => accounts.push((thread.account_id.clone(), vec![entry])),
        }
    }
    accounts
        .into_iter()
        .map(|(account_id, threads)| {
            let count = |label: &Label| {
                let carries = |(_, labels): &&Labelled| has(labels, &label.name);
                threads.iter().filter(carries).count()
            };
            let labels = ui.data.labels.of_user(&account_id);
            let labels = labels.map(|label| (label.clone(), count(label))).collect();
            Group {
                account_id,
                labels,
                threads: threads.into(),
            }
        })
        .collect()
}

impl Group {
    fn entries(self, win: WindowId, look: Look) -> Vec<Entry<Ui>> {
        let total = self.threads.len();
        let is_empty = self.labels.is_empty();
        let items = self.labels.into_iter().map(|(label, count)| {
            let is_applied = count == total;
            let some = text("Some")
                .font(font::sized(10.0, font::leading::RELAXED))
                .color(look.theme.muted_foreground);
            let mut item = MenuItem::check(
                row_id(&self.account_id, &label),
                label.name.as_str(),
                is_applied,
            )
            .start(tag(look, &label));
            if count > 0 && !is_applied {
                item = item.end(some);
            }
            let threads = Rc::clone(&self.threads);
            item.on_select(move |ui: &mut Ui, tx| {
                let threads = differing(&threads, &label.name, !is_applied);
                let change = change(&label, !is_applied);
                act(ui, win, Action::SetLabel(change), threads, tx);
            })
        });
        let mut entries = vec![Entry::Group(
            format!("{} · {total}", self.account_id),
            items.collect(),
        )];
        if is_empty {
            entries.push(note(look, "No labels for this account"));
        }
        entries
    }
}

/// The conversations that do not have it so already.
fn differing(threads: &[Labelled], name: &str, applied: bool) -> Vec<ThreadKey> {
    threads
        .iter()
        .filter(|(_, labels)| has(labels, name) != applied)
        .map(|(thread, _)| thread.clone())
        .collect()
}

// ---------------------------------------------------------------- Shared

impl Picker {
    fn is_open(&self, menu: &str) -> bool {
        self.menu == menu && self.state.is_open()
    }
}

fn build(
    ui: &Ui,
    win: WindowId,
    look: Look,
    menu: Menu<Ui>,
    key: &'static str,
    button: Button,
    layer: &mut Vec<El>,
) -> El {
    let closed = MenuState::default();
    let state = ui
        .window(win)
        .map(|window| &window.labels.picker)
        .filter(|picker| picker.is_open(key))
        .map_or(&closed, |picker| &picker.state);
    menu.build(
        look,
        button,
        state,
        move |ui: &mut Ui| ui.window_mut(win).labels.picker.of(key),
        layer,
    )
}

fn change(label: &Label, applied: bool) -> LabelChange {
    LabelChange {
        applied,
        id: label.id.clone(),
        name: label.name.clone(),
    }
}

fn tag(look: Look, label: &Label) -> El {
    let color = label.color.as_ref();
    let color = color.and_then(|color| rune::hex(&color.background));
    icon(&TAG_FILLED, 14.0).color(color.unwrap_or(look.theme.muted_foreground))
}

/// A row that only says something.
fn note(look: Look, words: &str) -> Entry<Ui> {
    Entry::Note(
        row()
            .role("menuitem")
            .label(words)
            .disabled(true)
            .min_h(ROW)
            .items_center()
            .px(8.0)
            .py(4.0)
            .child(
                text(words.to_owned())
                    .font(font::XS_RELAXED)
                    .color(look.theme.muted_foreground)
                    .wrap()
                    .shrink()
                    .min_w(0.0)
                    .a11y_hidden(),
            ),
    )
}
