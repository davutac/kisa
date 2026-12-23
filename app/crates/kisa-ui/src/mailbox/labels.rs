//! Labels in the list: the pills of a row, and the selection bar's menu.

use super::actions::{Action, LabelChange, act};
use super::selection::checked;
use crate::data::label_names::{
    INBOX, SENT, SPAM, STARRED, TRASH, UNREAD, compare, display, has, is_system, sort_names,
};
use crate::data::labels::{label_key, name_order};
use crate::hotkeys::Command;
use crate::shell::tip::Tip;
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{
    AccountId, Label, LabelColor, Mailbox, MailboxPlace, ThreadKey, ThreadSummary,
};
use kisa_kit::icons::lucide::TAG_FILLED;
use kisa_kit::ui::badge::count;
use kisa_kit::ui::button::Button;
use kisa_kit::ui::menu::{Entry, Menu, MenuItem, MenuWidth};
use kisa_kit::{Look, font};
use rune::{Align, El, Side, icon, row, text};
use std::rc::Rc;

/// More labels than this are only counted.
const SHOWN: usize = 2;
const WIDEST: f32 = 224.0;
const MENU: &str = "bulk-labels";

/// The label of the mailbox on screen. Its rows leave it out, since they all carry it.
pub(super) fn of_place(place: &MailboxPlace) -> &str {
    match place {
        MailboxPlace::System(Mailbox::Inbox) => INBOX,
        MailboxPlace::System(Mailbox::Sent) => SENT,
        MailboxPlace::System(Mailbox::Spam) => SPAM,
        MailboxPlace::System(Mailbox::Starred) => STARRED,
        MailboxPlace::System(Mailbox::Trash) => TRASH,
        MailboxPlace::Label(name) => name,
    }
}

// ---------------------------------------------------------------- In a row

fn is_omitted(label: &str, omitted: &str) -> bool {
    label == omitted
        || (!is_system(label) && !is_system(omitted) && label_key(label) == label_key(omitted))
}

/// What [`pills`] reads besides the conversation: whether system labels show, and the colours.
pub(super) fn version(ui: &Ui, thread: &ThreadSummary) -> (bool, Vec<Option<LabelColor>>) {
    let labels = &ui.data.labels;
    let color = |name: &String| labels.color(&thread.account_id, name).cloned();
    let settings = &ui.data.account_settings;
    (
        settings.shows_system_labels(&thread.account_id),
        thread.labels.iter().map(color).collect(),
    )
}

/// The row's labels, without those that its marks or its mailbox say already.
pub(super) fn pills(
    ui: &Ui,
    look: Look,
    thread: &ThreadSummary,
    omitted: Option<&str>,
) -> Option<El> {
    let settings = &ui.data.account_settings;
    let shows_system = settings.shows_system_labels(&thread.account_id);
    let mut names: Vec<String> = thread
        .labels
        .iter()
        .filter(|label| {
            ![UNREAD, STARRED, SENT].contains(&label.as_str())
                && (shows_system || !is_system(label))
                && !omitted.is_some_and(|omitted| is_omitted(label, omitted))
        })
        .cloned()
        .collect();
    if names.is_empty() {
        return None;
    }
    if names.len() > 1 {
        sort_names(name_order(ui), &mut names);
    }
    let pills = names.iter().take(SHOWN).map(|name| {
        let color = ui.data.labels.color(&thread.account_id, name);
        pill(look, display(name), color)
    });
    let mut group = row()
        .max_w_frac(0.42)
        .min_w(0.0)
        .items_center()
        .gap(4.0)
        .children(pills);
    if let Some(more) = names.len().checked_sub(SHOWN).filter(|more| *more > 0) {
        let plural = if more == 1 { "" } else { "s" };
        group = group
            .child(count(look, format!("+{more}")).label(format!("{more} more label{plural}")));
    }
    Some(group)
}

fn pill(look: Look, name: impl Into<String>, color: Option<&LabelColor>) -> El {
    let theme = look.theme;
    let own = color.and_then(|color| rune::hex(&color.background).zip(rune::hex(&color.text)));
    let (fill, ink) = own.unwrap_or((theme.muted, theme.muted_foreground));
    row()
        .h(20.0)
        .max_w(WIDEST)
        .shrink()
        .min_w(0.0)
        .px(9.0)
        .items_center()
        .radius(10.0)
        .fill(fill)
        .child(
            text(name.into())
                .font(font::medium(font::XS))
                .color(ink)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
}

// ---------------------------------------------------------------- For the selection

/// The ticked conversations of one account.
struct Group {
    account_id: AccountId,
    threads: Vec<Rc<ThreadSummary>>,
}

fn groups(ui: &Ui) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for thread in checked(ui) {
        match groups
            .iter_mut()
            .find(|group| group.account_id == thread.account_id)
        {
            Some(group) => group.threads.push(thread),
            None => groups.push(Group {
                account_id: thread.account_id.clone(),
                threads: vec![thread],
            }),
        }
    }
    groups
}

fn item_id(account_id: &AccountId, label: &Label) -> String {
    format!("{account_id}:{}", label.id)
}

fn sorted(ui: &Ui, account_id: &AccountId) -> Vec<Label> {
    let mut labels: Vec<Label> = ui.data.labels.of_user(account_id).cloned().collect();
    let order = name_order(ui);
    labels.sort_by(|one, other| compare(order, &one.name, &other.name));
    labels
}

/// What takes the focus when the menu opens by its key: its first label, or the menu itself.
pub(super) fn first_item(ui: &Ui) -> String {
    let menu = format!("{MENU}-menu");
    groups(ui)
        .iter()
        .find_map(|group| {
            let labels = sorted(ui, &group.account_id);
            Some(format!(
                "{menu}-{}",
                item_id(&group.account_id, labels.first()?)
            ))
        })
        .unwrap_or(menu)
}

/// The bar's button, with its menu on `layer` while that is open.
pub(super) fn menu(ui: &Ui, look: Look, trigger: Button, layer: &mut Vec<El>) -> El {
    let state = &ui.main().mailbox.label_menu;
    let mut menu = Menu::new(MENU)
        .label("Labels for selected conversations")
        .side(Side::Top)
        .align(Align::Center)
        .width(MenuWidth::Points(240.0));
    if state.is_open() {
        menu = menu.entries(entries(ui, look));
    }
    let trigger = menu.build(
        look,
        trigger,
        state,
        |ui: &mut Ui| &mut ui.main_mut().mailbox.label_menu,
        layer,
    );
    Tip::new(Side::Top, "Labels")
        .command(Command::MailboxManageLabels)
        .on(ui, look, layer, &format!("{MENU}-trigger"), trigger)
}

fn entries(ui: &Ui, look: Look) -> Vec<Entry<Ui>> {
    let groups: Vec<(Group, Vec<Label>)> = groups(ui)
        .into_iter()
        .map(|group| {
            let labels = sorted(ui, &group.account_id);
            (group, labels)
        })
        .collect();
    if groups.iter().all(|(_, labels)| labels.is_empty()) {
        let is_loading = groups
            .iter()
            .any(|(group, _)| ui.data.labels.catalog(&group.account_id).is_none());
        let words = if is_loading {
            "Loading labels…"
        } else {
            "No labels"
        };
        return vec![Entry::Note(note(look, words))];
    }
    let mut entries = Vec::new();
    for (group, labels) in &groups {
        if !entries.is_empty() {
            entries.push(Entry::Separator);
        }
        let name = format!("{} · {}", group.account_id, group.threads.len());
        let items = labels.iter().map(|label| item(look, group, label));
        entries.push(Entry::Group(name, items.collect()));
        if labels.is_empty() {
            entries.push(Entry::Note(note(look, "No labels for this account")));
        }
    }
    entries
}

fn note(look: Look, words: &str) -> El {
    row().px(8.0).py(6.0).child(
        text(words.to_owned())
            .font(font::XS_RELAXED)
            .color(look.theme.muted_foreground),
    )
}

/// Choosing a label puts it on every conversation, unless all have it: then it comes off. Only those
/// it changes are sent, so that Undo leaves the others alone.
fn item(look: Look, group: &Group, label: &Label) -> MenuItem<Ui> {
    let theme = look.theme;
    let carrying = group
        .threads
        .iter()
        .filter(|thread| has(&thread.labels, &label.name))
        .count();
    let applied = carrying < group.threads.len();
    let color = label
        .color
        .as_ref()
        .and_then(|color| rune::hex(&color.background));
    let art = icon(&TAG_FILLED, 14.0).color(color.unwrap_or(theme.muted_foreground));
    let mut item =
        MenuItem::check(item_id(&group.account_id, label), &label.name, !applied).start(art);
    if carrying > 0 && applied {
        item = item.end(
            row().grow(1.0).justify_end().child(
                text("Some")
                    .font(font::sized(10.0, font::leading::RELAXED))
                    .color(theme.muted_foreground),
            ),
        );
    }
    let targets: Vec<ThreadKey> = group
        .threads
        .iter()
        .filter(|thread| has(&thread.labels, &label.name) != applied)
        .map(|thread| thread.key())
        .collect();
    let change = LabelChange {
        applied,
        id: label.id.clone(),
        name: label.name.clone(),
    };
    item.on_select(move |ui: &mut Ui, tx| {
        act(
            ui,
            MAIN,
            Action::SetLabel(change.clone()),
            targets.clone(),
            tx,
        );
    })
}
