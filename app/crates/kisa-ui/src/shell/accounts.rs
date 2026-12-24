//! All accounts, then each account with its mailboxes and labels under it.

use super::favorites::hold_place;
use super::row::{self, Art, LitBy, NESTED, Row, Trailing, panel, with_unread};
use super::{labels, row::HEIGHT};
use crate::data;
use crate::hotkeys::{Command, OPEN_ACCOUNT};
use crate::nav::{self, INBOX, Page, Target, is_same_place, mailbox_name};
use crate::ui::Ui;
use kisa_contracts::{
    Account, AccountId, AccountProvider, IndexProgress, IndexStatus, Mailbox, MailboxPlace,
};
use kisa_kit::icons::{
    self,
    lucide::{CIRCLE_ALERT, GRIP_VERTICAL, HOUSE, SEND, SHIELD_ALERT, STAR, TRASH_2, USER_ROUND},
};
use kisa_kit::island::fade;
use kisa_kit::motion::secs;
use kisa_kit::paint::radius;
use kisa_kit::spinner::spinner;
use kisa_kit::ui::progress::progress_ring;
use kisa_kit::ui::sortable::SortableList;
use kisa_kit::{Look, Theme};
use kisa_shared::index_progress::index_ratio;
use rune::{Anim, Color, Cursor, Cx, El, Icon, Shadow, Tx, col, el};

const LIST: &str = "sidebar-accounts";
const REORDER_HINT: &str =
    "Press Space to pick up the account, the arrow keys to move it, and Space again to drop it.";

/// No Inbox: an account's own row opens it.
const MAILBOXES: [(Mailbox, &Icon, Command); 4] = [
    (Mailbox::Starred, &STAR, Command::AppToggleStarred),
    (Mailbox::Sent, &SEND, Command::AppToggleSent),
    (Mailbox::Spam, &SHIELD_ALERT, Command::AppToggleSpam),
    (Mailbox::Trash, &TRASH_2, Command::AppToggleTrash),
];

pub fn accounts(ui: &Ui, look: Look, cx: &mut Cx<Ui>, layer: &mut Vec<El>) -> El {
    // The combined Inbox only: the other mailboxes and the labels belong to each account.
    let all = Row::new("all-accounts", "All accounts", Art::Icon(&HOUSE))
        .command(Some(Command::AppOpenAllAccounts))
        .current(is_in_scope(ui, None))
        .build(ui, look, layer, |ui: &mut Ui, tx| {
            nav::open_account(ui, None, tx);
        });

    let mut list = SortableList::new(LIST, "Accounts").gap(2.0);
    for (at, account) in ui.data.accounts.all().iter().enumerate() {
        let account_id = &account.account_id;
        // By the order last dropped, as the commands go, never by where a move has the row now.
        let row = account_row(ui, look, layer, account, OPEN_ACCOUNT.get(at).copied());
        let grip = grip(ui, look, account);
        let rows = mailboxes(ui, look, cx, layer, account_id);
        let theme = look.theme;
        list = list.row(account_id.as_str(), account_id.as_str(), move |handle| {
            let mut grip = handle.wire(grip);
            let mut item = col().w_full().items_stretch();
            if handle.is_moving() {
                grip = grip.box_shadow(ring(theme));
                item = item.fill(theme.sidebar).radius(radius::MD);
            }
            // The handle lights the row it lies on, whose button cannot hold another.
            let head = el().h(HEIGHT).hover_group_pointer().child(row).child(grip);
            item.child(head).child(rows)
        });
    }
    let list = list.build(
        look,
        &ui.main().shell.sorting,
        |ui: &mut Ui| &mut ui.main_mut().shell.sorting,
        |ui: &mut Ui, order: Vec<String>, _: &mut Tx| {
            let order: Vec<AccountId> = order
                .into_iter()
                .filter_map(|account_id| AccountId::new(account_id).ok())
                .collect();
            data::accounts::reorder(ui, &order);
        },
    );
    col().items_stretch().gap(2.0).child(all).child(list)
}

/// Whether the mailbox page shows this scope, whatever mailbox of it.
pub fn is_in_scope(ui: &Ui, account_id: Option<&AccountId>) -> bool {
    nav::page(ui) == Page::Mailbox && ui.main().nav.account() == account_id
}

/// An account's row stands for its Inbox. It also reads as current for its other mailboxes while
/// their rows are hidden, so that the place on screen always has a row.
fn is_current(ui: &Ui, account_id: &AccountId, is_expanded: bool) -> bool {
    let is_below = is_expanded && !is_same_place(ui.main().nav.place(), &INBOX);
    is_in_scope(ui, Some(account_id)) && !is_below && !hold_place(ui)
}

/// Opens the account's Inbox and shows its mailboxes. On its Inbox it shows or hides them instead,
/// unless a conversation lies over the list: then it goes back to the list.
pub fn select(ui: &mut Ui, account_id: &AccountId, tx: &mut Tx) {
    let inbox = Target {
        account_id: Some(account_id.clone()),
        place: INBOX,
    };
    if !nav::is_current(ui, &inbox) {
        ui.prefs.set_scope_expanded(account_id, true);
    } else if ui.main().reader.is_none() {
        let is_expanded = ui.prefs.is_scope_expanded(account_id);
        ui.prefs.set_scope_expanded(account_id, !is_expanded);
        return;
    }
    nav::open_account(ui, inbox.account_id, tx);
}

// ---------------------------------------------------------------- What the account is doing

enum Status<'a> {
    Idle,
    Syncing,
    NeedsSignIn,
    Indexing(&'a IndexProgress),
}

/// Each try to sign in again is a sync, so syncing wins.
fn status<'a>(ui: &'a Ui, account_id: &AccountId) -> Status<'a> {
    if ui.data.index.is_syncing(account_id) {
        return Status::Syncing;
    }
    match ui.data.index.of(account_id) {
        Some(progress) if progress.status == IndexStatus::Paused => Status::NeedsSignIn,
        Some(progress) if progress.status == IndexStatus::Running => Status::Indexing(progress),
        _ => Status::Idle,
    }
}

#[expect(clippy::cast_possible_truncation, reason = "a share from 0 to 1")]
fn status_icon(look: Look, account: &Account, status: &Status<'_>) -> El {
    let theme = look.theme;
    let (key, art) = match status {
        Status::Syncing => (
            "syncing",
            spinner(look, 16.0).color(theme.sidebar_foreground),
        ),
        Status::NeedsSignIn => (
            "needs-sign-in",
            icons::stroke(&CIRCLE_ALERT, 16.0, 2.0).color(theme.destructive),
        ),
        Status::Indexing(progress) => {
            let share = index_ratio(progress).map(|share| share as f32);
            let ring = progress_ring(look, "Indexing progress", share, 16.0, theme.primary);
            ("indexing", ring)
        }
        Status::Idle => (
            "idle",
            provider_icon(look, account.provider, theme.sidebar_foreground),
        ),
    };
    // One fades into the other. Mail is checked often, and a switch would catch the eye each time.
    let shell = el()
        .key(key)
        .pin(Some(0.0), Some(0.0), None, None)
        .size(16.0, 16.0);
    let curve = look.motion.css_transition(secs::DEFAULT);
    el().size(16.0, 16.0)
        .mount_whole()
        .child(fade(shell, curve, art))
}

/// The logo of the service an account is on, or a person for any other server.
/// `ink` is the person's: the logos have colours of their own.
pub fn provider_icon(look: Look, provider: AccountProvider, ink: Color) -> El {
    match provider {
        AccountProvider::Gmail => icons::gmail(16.0),
        AccountProvider::Icloud => icons::icloud(look, 16.0),
        AccountProvider::Outlook => icons::outlook(16.0),
        AccountProvider::Imap => icons::stroke(&USER_ROUND, 16.0, 2.0).color(ink),
    }
}

// ---------------------------------------------------------------- The row

fn account_row(
    ui: &Ui,
    look: Look,
    layer: &mut Vec<El>,
    account: &Account,
    command: Option<Command>,
) -> El {
    let account_id = &account.account_id;
    let is_expanded = ui.prefs.is_scope_expanded(account_id);
    let unread = ui.data.unread.counts(Some(account_id)).inbox;
    let status = status(ui, account_id);

    let mut name = account_id.as_str().to_owned();
    let mut details: Vec<String> = account.display_name.clone().into_iter().collect();
    match &status {
        Status::NeedsSignIn => {
            name.push_str(", cannot sign in");
            details.push("Cannot sign in. See Settings.".to_owned());
        }
        Status::Indexing(progress) => details.push(match index_ratio(progress) {
            Some(share) => format!("Indexing mail — {:.0}%", (share * 100.0).round()),
            None => "Indexing mail".to_owned(),
        }),
        Status::Idle | Status::Syncing => {}
    }

    let pressed = account_id.clone();
    Row::new(row_key(account_id), account_id.as_str(), Art::None)
        .name(with_unread(name, unread.into()))
        .current(is_current(ui, account_id, is_expanded))
        .command(command)
        .details(details)
        .expanded(is_expanded)
        .busy(matches!(status, Status::Syncing | Status::Indexing(_)))
        .lit_by(LitBy::Parent)
        .trailing(Trailing::Unread(unread.into()))
        .trailing(Trailing::Chevron(is_expanded))
        .build(ui, look, layer, move |ui: &mut Ui, tx| {
            select(ui, &pressed, tx);
        })
}

pub fn row_key(account_id: &AccountId) -> String {
    format!("account-{account_id}")
}

/// Lies over the row's empty icon place and shows the account's status there, or a grip while the
/// pointer or the keyboard is on it. Dragging moves the account; a click does what the row does.
fn grip(ui: &Ui, look: Look, account: &Account) -> El {
    let account_id = &account.account_id;
    let ink = look.theme.sidebar_foreground;
    let status = status_icon(look, account, &status(ui, account_id));
    let pressed = account_id.clone();
    el().key(format!("grip-{account_id}"))
        .pin(Some(row::INSET), Some(8.0), None, None)
        .size(16.0, 16.0)
        .radius(radius::SM)
        .cursor(Cursor::Grab)
        .role("button")
        .label(format!("Reorder {account_id}"))
        .description(REORDER_HINT)
        .focusable(true)
        .hover_group()
        .child(
            el().group_opacity(1.0, 0.0)
                .group_motion(Anim::INSTANT, Anim::INSTANT)
                .child(status)
                .a11y_hidden(),
        )
        .child(
            icons::stroke(&GRIP_VERTICAL, 16.0, 2.0)
                .color(ink)
                .pin(Some(0.0), Some(0.0), None, None)
                .group_opacity(0.0, 1.0)
                .group_motion(Anim::INSTANT, Anim::INSTANT)
                .a11y_hidden(),
        )
        .on_press(move |ui: &mut Ui, tx: &mut Tx| select(ui, &pressed, tx))
}

/// The focus ring, for a row that has been picked up.
fn ring(theme: &Theme) -> Shadow {
    Shadow {
        x: 0.0,
        y: 0.0,
        blur: 0.0,
        spread: 2.0,
        color: theme.ring,
        inset: false,
    }
}

// ---------------------------------------------------------------- Below the row

/// Starred, Sent, Spam, Trash and the labels of one account. The shortcuts act on the scope on
/// screen, so only that account's rows show them.
fn mailboxes(
    ui: &Ui,
    look: Look,
    cx: &mut Cx<Ui>,
    layer: &mut Vec<El>,
    account_id: &AccountId,
) -> El {
    let is_open = ui.prefs.is_scope_expanded(account_id);
    let key = format!("account-{account_id}-mailboxes");
    panel(look, cx, &key, is_open, |cx| {
        let is_scope = ui.main().nav.account() == Some(account_id);
        let mut rows: Vec<El> = MAILBOXES
            .into_iter()
            .map(|(mailbox, art, command)| {
                let label = mailbox_name(mailbox);
                let target = Target {
                    account_id: Some(account_id.clone()),
                    place: MailboxPlace::System(mailbox),
                };
                let unread = if mailbox == Mailbox::Spam {
                    ui.data.unread.counts(Some(account_id)).spam
                } else {
                    0
                };
                Row::new(format!("{label}-{account_id}"), label, Art::Icon(art))
                    .name(with_unread(format!("{label}, {account_id}"), unread.into()))
                    .inset(NESTED)
                    .current(nav::is_current(ui, &target))
                    .command(is_scope.then_some(command))
                    .trailing(Trailing::Unread(unread.into()))
                    .build(ui, look, layer, move |ui: &mut Ui, tx| {
                        nav::toggle(ui, target.clone(), tx);
                    })
            })
            .collect();
        rows.extend(labels::labels(ui, look, cx, layer, account_id));
        rows
    })
}
