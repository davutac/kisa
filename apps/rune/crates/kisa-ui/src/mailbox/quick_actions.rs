//! What a row offers under the pointer, or while it is current: two columns of buttons at its end.
//! Read stands with Star (or Not spam), Archive with Trash. Two actions share one column, and one that
//! is alone in its column fills it.

use super::actions::Action;
use super::availability::{can_archive, can_star, destructive_action};
use super::commands::act_on_row;
use super::scroll::LIST;
use crate::data::label_names::{STARRED, has};
use crate::hotkeys::{self, Command};
use crate::ui::Ui;
use kisa_contracts::{Mailbox, MailboxPlace, ThreadSummary};
use kisa_kit::Look;
use kisa_kit::icons;
use kisa_kit::icons::lucide::{ARCHIVE, INBOX, MAIL, MAIL_OPEN, STAR, STAR_FILLED, TRASH_2};
use kisa_kit::island::fade;
use kisa_kit::motion::secs;
use kisa_kit::theme::pct;
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::toggle::{PressedLook, Toggle};
use kisa_shared::places::is_listed_in;
use rune::{AnimExt, Color, El, Icon, Tx, col, row};

const COLUMN: f32 = 48.0;
const FADE: f32 = 0.18;
const DELAY: f32 = 0.05;

/// One button, before it is drawn.
struct Item {
    id: &'static str,
    art: &'static Icon,
    title: &'static str,
    name: String,
    action: Action,
    command: Command,
    /// Its other key: Mark as read has one of its own beside the toggle's.
    also: Option<Command>,
    /// A star that is on or off.
    pressed: Option<bool>,
}

/// The columns from left to right.
pub(super) struct QuickActions(Vec<Vec<Item>>);

impl QuickActions {
    pub fn of(thread: &ThreadSummary, name: &str) -> Self {
        let mut first = vec![read(thread, name)];
        first.extend(second_of_read(thread, name));
        let mut second = Vec::new();
        if can_archive(&thread.places) {
            second.push(Item {
                id: "archive",
                art: &ARCHIVE,
                title: "Archive",
                name: format!("Archive {name}"),
                action: Action::Archive,
                command: Command::MailboxArchiveThread,
                also: None,
                pressed: None,
            });
        }
        second.push(removal(thread, name));
        if first.len() + second.len() <= 2 {
            first.append(&mut second);
            return Self(vec![first]);
        }
        Self(vec![first, second])
    }

    pub fn width(&self) -> f32 {
        COLUMN * self.0.len() as f32
    }

    /// The keys of the buttons, for the arrows that walk along the row.
    pub fn keys(&self, row: &str) -> Vec<String> {
        let items = self.0.iter().flatten();
        items.map(|item| format!("{row}-{}", item.id)).collect()
    }

    /// `height` is the row's without the line under it.
    pub fn view(
        self,
        ui: &Ui,
        look: Look,
        thread: &ThreadSummary,
        row_key: &str,
        height: f32,
        shows_keys: bool,
    ) -> El {
        let width = self.width();
        let columns = self.0.into_iter().map(|items| {
            let each = height / items.len() as f32;
            let buttons = items
                .into_iter()
                .map(|item| item.view(ui, look, thread, row_key, each, shows_keys));
            col().w(COLUMN).h(height).children(buttons)
        });
        let panel = row().h(height).fill(look.theme.card).children(columns);
        let shell = row()
            .key("actions")
            .pin(None, Some(0.0), Some(0.0), None)
            .size(width, height);
        fade(shell, look.motion.motion_tween(FADE).delay(DELAY), panel)
    }
}

impl Item {
    fn view(
        self,
        ui: &Ui,
        look: Look,
        thread: &ThreadSummary,
        row_key: &str,
        height: f32,
        shows_keys: bool,
    ) -> El {
        let theme = look.theme;
        let key = format!("{row_key}-{}", self.id);
        let is_removal = matches!(self.action, Action::Trash | Action::DeleteForever);
        let run = {
            let (thread, action) = (thread.clone(), self.action);
            move |ui: &mut Ui, tx: &mut Tx| {
                // The keyboard stays with the list, not with a button that may go with its row.
                if !tx.by_keys() {
                    tx.focus(LIST, false);
                }
                act_on_row(ui, action.clone(), &thread, tx);
            }
        };
        let face = |button: Button| {
            button
                .icon_size(16.0)
                .corners([0.0; 4])
                .height(height)
                .grow()
                .steady()
        };
        let button = match self.pressed {
            Some(is_on) => Toggle::new(key, self.name, is_on)
                .icon(self.art)
                .pressed_look(PressedLook::Same)
                .face(|button| {
                    face(button).ink(if is_on {
                        theme.mail_star
                    } else {
                        theme.muted_foreground
                    })
                })
                .on_toggle(run)
                .build(look),
            None if is_removal => {
                let button = Button::new(key)
                    .name(self.name)
                    .variant(Variant::Ghost)
                    .size(Size::Icon);
                let ink = theme.muted_foreground;
                quiet_destructive(look, face(button).on_press(run), 16.0, ink)
            }
            None => face(Button::icon_only(key, self.name, self.art))
                .ink(theme.muted_foreground)
                .on_press(run)
                .build(look),
        };
        // The buttons fill the row to its edge, where a ring around them would be cut off.
        let button = button.tab_index(-1).focus_ring(2.0, -2.0, theme.ring);
        let button = if shows_keys {
            hotkeys::help(ui, button, self.title, self.command, self.also)
        } else {
            button.help(self.title)
        };
        row().w(COLUMN).h(height).child(button)
    }
}

/// A bin that is red only under the pointer, so that a row of buttons does not shout.
pub(super) fn quiet_destructive(look: Look, button: Button, size: f32, ink: Color) -> El {
    let theme = look.theme;
    let curve = look.motion.css_transition(secs::DEFAULT);
    let bin = icons::stroke(&TRASH_2, size, 2.0)
        .color(ink)
        .group_color(theme.destructive)
        .group_motion(curve, curve);
    let fill = pct(theme.destructive, theme.pick(0.1, 0.2));
    button.start(bin).build(look).hover_fill(fill)
}

fn read(thread: &ThreadSummary, name: &str) -> Item {
    let is_unread = thread.is_unread;
    Item {
        id: "read",
        art: if is_unread { &MAIL_OPEN } else { &MAIL },
        title: if is_unread {
            "Mark as read"
        } else {
            "Mark as unread"
        },
        name: format!(
            "Mark {name} as {}",
            if is_unread { "read" } else { "unread" }
        ),
        action: Action::SetUnread(!is_unread),
        command: Command::MailboxToggleThreadRead,
        also: Some(if is_unread {
            Command::MailboxMarkRead
        } else {
            Command::MailboxMarkUnread
        }),
        pressed: None,
    }
}

fn second_of_read(thread: &ThreadSummary, name: &str) -> Option<Item> {
    if is_listed_in(&thread.places, &MailboxPlace::System(Mailbox::Spam)) {
        return Some(Item {
            id: "not-spam",
            art: &INBOX,
            title: "Not spam",
            name: format!("Mark {name} as not spam"),
            action: Action::NotSpam,
            command: Command::MailboxNotSpam,
            also: None,
            pressed: None,
        });
    }
    let is_starred = has(&thread.labels, STARRED);
    can_star(&thread.places).then(|| Item {
        id: "star",
        art: if is_starred { &STAR_FILLED } else { &STAR },
        title: if is_starred { "Remove star" } else { "Star" },
        name: format!("Star {name}"),
        action: Action::SetStarred(!is_starred),
        command: Command::MailboxToggleThreadStar,
        also: None,
        pressed: Some(is_starred),
    })
}

fn removal(thread: &ThreadSummary, name: &str) -> Item {
    let action = destructive_action(&thread.places);
    let is_forever = action == Action::DeleteForever;
    Item {
        id: "remove",
        art: &TRASH_2,
        title: if is_forever {
            "Delete forever"
        } else {
            "Move to trash"
        },
        name: if is_forever {
            format!("Permanently delete {name}")
        } else {
            format!("Trash {name}")
        },
        action,
        command: Command::MailboxTrashThread,
        also: None,
        pressed: None,
    }
}
