//! What the list says instead of rows, and after the last one.

use super::commands::retry;
use crate::hotkeys::{self, Command};
use crate::nav;
use crate::ui::Ui;
use kisa_contracts::{IndexStatus, Mailbox, MailboxPlace};
use kisa_kit::icons::lucide::{
    CIRCLE_ALERT, INBOX, SEARCH, SEND, SHIELD_ALERT, STAR, TAG, TRASH_2,
};
use kisa_kit::paint::radius;
use kisa_kit::spinner::spinner;
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::empty::Empty;
use kisa_kit::{Look, font};
use rune::{El, Icon, LiveRegion, Tx, col, row, text};

pub(crate) enum Placeholder {
    Loading(&'static str),
    Failed {
        title: &'static str,
        error: String,
    },
    Empty {
        icon: &'static Icon,
        title: String,
        description: String,
    },
}

/// The line after the last conversation.
pub(crate) enum Trailing {
    None,
    Note(String),
    Failed(String),
}

impl Placeholder {
    pub fn search(title: &str, description: &str) -> Self {
        Self::Empty {
            icon: &SEARCH,
            title: title.to_owned(),
            description: description.to_owned(),
        }
    }

    pub(super) fn view(self, ui: &Ui, look: Look) -> El {
        let empty = match self {
            Self::Loading(title) => Empty::new(title).media(
                col()
                    .size(32.0, 32.0)
                    .radius(radius::MD)
                    .center()
                    .fill(look.theme.muted)
                    .child(spinner(look, 16.0).color(look.theme.foreground)),
            ),
            Self::Failed { title, error } => Empty::new(title)
                .description(error)
                .icon(&CIRCLE_ALERT)
                .child(retry_button(ui, look)),
            Self::Empty {
                icon,
                title,
                description,
            } => Empty::new(title).description(description).icon(icon),
        };
        col()
            .w_full()
            .h_full()
            .padding(16.0)
            .live_region(LiveRegion::Polite)
            .child(empty.build(look))
    }
}

impl Trailing {
    pub(super) fn view(self, ui: &Ui, look: Look) -> Option<El> {
        let theme = look.theme;
        let line = row().w_full().py(16.0).items_center().justify_center();
        Some(match self {
            Self::None => return None,
            Self::Note(words) => line.child(
                text(words)
                    .font(font::SM)
                    .color(theme.muted_foreground)
                    .live_region(LiveRegion::Polite),
            ),
            Self::Failed(error) => line
                .gap(8.0)
                .child(
                    text(error)
                        .font(font::SM)
                        .color(theme.destructive)
                        .live_region(LiveRegion::Polite),
                )
                .child(retry_button(ui, look)),
        })
    }
}

fn retry_button(ui: &Ui, look: Look) -> El {
    let button = Button::new("retry-load")
        .label("Try again")
        .variant(Variant::Secondary)
        .size(Size::Xs)
        .on_press(|ui: &mut Ui, tx: &mut Tx| retry(ui, tx))
        .build(look);
    hotkeys::help(ui, button, "Try again", Command::MailboxReload, None)
}

/// The mailbox without rows: being read, failed, or empty.
pub(super) fn of_mailbox(ui: &Ui) -> Placeholder {
    let feed = &ui.main().mailbox.feed;
    if feed.is_first_load() || (feed.has_more() && feed.failure().is_none()) {
        return Placeholder::Loading("Checking the post…");
    }
    if let Some(error) = feed.failure() {
        return Placeholder::Failed {
            title: "Could not load this mailbox",
            error: error.to_owned(),
        };
    }
    let is_unread = ui.prefs.unread_only();
    let (icon, title, description): (&'static Icon, _, String) = match ui.main().nav.place() {
        MailboxPlace::System(mailbox) => {
            let (icon, title, description) = of_system(*mailbox, is_unread);
            (icon, title, description.to_owned())
        }
        MailboxPlace::Label(name) if is_unread => (
            &TAG,
            "Nothing unread here",
            format!("Everything labeled {name} has been read."),
        ),
        MailboxPlace::Label(name) => (
            &TAG,
            "No conversations with this label",
            format!("Conversations labeled {name} will appear here."),
        ),
    };
    Placeholder::Empty {
        icon,
        title: title.to_owned(),
        description,
    }
}

fn of_system(mailbox: Mailbox, is_unread: bool) -> (&'static Icon, &'static str, &'static str) {
    match (mailbox, is_unread) {
        (Mailbox::Inbox, false) => (
            &INBOX,
            "A rare sight: inbox zero",
            "No mail here yet. Kisa is checking the post in the background.",
        ),
        (Mailbox::Inbox, true) => (
            &INBOX,
            "Inbox zero, achieved",
            "Nothing unread. The tiny red badge has been defeated.",
        ),
        (Mailbox::Starred, false) => (
            &STAR,
            "No starred conversations",
            "Star a conversation to keep it here.",
        ),
        (Mailbox::Starred, true) => (
            &STAR,
            "Nothing unread here",
            "Every starred conversation has been read.",
        ),
        (Mailbox::Sent, _) => (
            &SEND,
            "No sent conversations yet",
            "Messages you send will appear here.",
        ),
        (Mailbox::Spam, false) => (
            &SHIELD_ALERT,
            "Suspiciously quiet",
            "The internet is behaving. For now.",
        ),
        (Mailbox::Spam, true) => (
            &SHIELD_ALERT,
            "Nothing new to investigate",
            "You've caught up with the suspicious characters.",
        ),
        (Mailbox::Trash, _) => (
            &TRASH_2,
            "Trash is empty",
            "Conversations you delete will appear here.",
        ),
    }
}

/// More to read, a later page that failed, or how far back the index is.
pub(super) fn after_mailbox(ui: &Ui) -> Trailing {
    let feed = &ui.main().mailbox.feed;
    if let Some(error) = feed.failure() {
        return Trailing::Failed(error.to_owned());
    }
    if feed.has_more() {
        return Trailing::Note("Fetching the next chapter…".to_owned());
    }
    indexing(ui).map_or(Trailing::None, Trailing::Note)
}

/// Spam is not indexed, so its list does not wait for the index.
fn indexing(ui: &Ui) -> Option<String> {
    if *ui.main().nav.place() == MailboxPlace::System(Mailbox::Spam) {
        return None;
    }
    let scope = nav::scope(ui);
    let running: Vec<_> = ui
        .data
        .index
        .all()
        .iter()
        .filter(|progress| {
            progress.status == IndexStatus::Running && scope.contains(&progress.account_id)
        })
        .collect();
    if running.is_empty() {
        return None;
    }
    let oldest = running
        .iter()
        .filter_map(|progress| progress.oldest_indexed_at)
        .min();
    Some(match oldest {
        Some(at) => format!(
            "Indexing your mail — back to {}",
            ui.clock.dates().month(at)
        ),
        None => "Indexing your mail…".to_owned(),
    })
}
