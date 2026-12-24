//! The bar that floats over the list while rows are ticked.

use super::actions::Action;
use super::commands::{Targets, run};
use super::labels;
use super::quick_actions::quiet_destructive;
use crate::hotkeys::Command;
use crate::shell::tip::Tip;
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_kit::icons::lucide::{
    ARCHIVE, INBOX, MAIL, MAIL_OPEN, SHIELD_ALERT, STAR, STAR_FILLED, TAG, X,
};
use kisa_kit::island::presence;
use kisa_kit::paint::{hairline, shadow, shadows};
use kisa_kit::theme::pct;
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::{Look, font};
use rune::{Easing, El, Icon, Side, Transition, Tx, el, row, text};

pub(super) const BAR: &str = "selection-bar";
const BUTTON: f32 = 32.0;
const PADDING: f32 = 6.0;
const RISE: f32 = 12.0;

/// One of its buttons.
struct Item<'a> {
    id: &'static str,
    art: &'static Icon,
    hint: &'static str,
    name: &'static str,
    /// What a press does. The keys of `also` show beside its own.
    command: Command,
    also: Option<Command>,
    is_disabled: bool,
    targets: &'a Targets,
}

pub(super) fn view(ui: &Ui, look: Look, layer: &mut Vec<El>) -> Option<El> {
    let count = ui.main().mailbox.checked.len();
    if count == 0 {
        return None;
    }
    let targets = Targets::of(ui)?;
    let theme = look.theme;
    // Delete forever asks first, and meanwhile the selection must stay as it was asked about.
    let is_waiting = ui
        .window(MAIN)
        .is_some_and(|window| window.confirms.is_open());
    let can = |command| targets.action(command).is_some();
    let base = |command| Item {
        id: "",
        art: &X,
        hint: "",
        name: "",
        command,
        also: None,
        is_disabled: is_waiting,
        targets: &targets,
    };
    let mut show = |item: Item<'_>| item.view(ui, look, layer);

    let counted = text(format!("{count} selected"))
        .font(font::tabular(font::XS))
        .color(theme.muted_foreground);
    let selection = row()
        .role("group")
        .label("Selection")
        .items_center()
        .child(row().h(BUTTON).px(10.0).items_center().child(counted))
        .child(show(Item {
            id: "clear",
            art: &X,
            hint: "Clear selection",
            name: "Clear conversation selection",
            ..base(Command::MailboxClearSelection)
        }));

    let mut actions = row().role("group").label("Message actions").items_center();
    if can(Command::MailboxArchiveThread) {
        actions = actions.child(show(Item {
            id: "archive",
            art: &ARCHIVE,
            hint: "Archive",
            name: "Archive selected conversations",
            ..base(Command::MailboxArchiveThread)
        }));
    }
    if can(Command::MailboxNotSpam) {
        actions = actions.child(show(Item {
            id: "not-spam",
            art: &INBOX,
            hint: "Not spam",
            name: "Mark selected conversations as not spam",
            ..base(Command::MailboxNotSpam)
        }));
    }
    let (reads, unreads) = (
        can(Command::MailboxMarkRead),
        can(Command::MailboxMarkUnread),
    );
    let toggle = Command::MailboxToggleThreadRead;
    actions = actions
        .child(show(Item {
            id: "read",
            art: &MAIL_OPEN,
            hint: "Mark as read",
            name: "Mark selected conversations as read",
            also: reads.then_some(toggle),
            is_disabled: is_waiting || !reads,
            ..base(Command::MailboxMarkRead)
        }))
        .child(show(Item {
            id: "unread",
            art: &MAIL,
            hint: "Mark as unread",
            name: "Mark selected conversations as unread",
            also: (!reads).then_some(toggle),
            is_disabled: is_waiting || !unreads,
            ..base(Command::MailboxMarkUnread)
        }));
    if let Some((action, _)) = targets.action(Command::MailboxToggleThreadStar) {
        let has_all = action == Action::SetStarred(false);
        actions = actions.child(show(Item {
            id: "star",
            art: if has_all { &STAR_FILLED } else { &STAR },
            hint: if has_all { "Remove star" } else { "Star" },
            name: if has_all {
                "Remove stars from selected conversations"
            } else {
                "Star selected conversations"
            },
            ..base(Command::MailboxToggleThreadStar)
        }));
    }
    let tags = round("bulk-labels-trigger", "Add or remove labels")
        .icon(&TAG)
        .icon_size(14.0)
        .disabled(is_waiting);
    let tags = labels::menu(ui, look, tags, layer);
    actions = actions.child(tags);

    let mut bar = row()
        .items_center()
        .gap(PADDING)
        .child(selection)
        .child(separator(look))
        .child(actions);
    let removal = targets.removal();
    let mut show = |item: Item<'_>| item.view(ui, look, layer);
    if removal.is_some() {
        bar = bar.child(separator(look));
    }
    if can(Command::MailboxReportSpam) {
        bar = bar.child(show(Item {
            id: "spam",
            art: &SHIELD_ALERT,
            hint: "Report spam",
            name: "Report selected conversations as spam",
            ..base(Command::MailboxReportSpam)
        }));
    }
    if let Some(action) = removal {
        let is_forever = action == Action::DeleteForever;
        bar = bar.child(show(Item {
            id: "remove",
            hint: if is_forever {
                "Delete forever"
            } else {
                "Move to trash"
            },
            name: if is_forever {
                "Permanently delete selected conversations"
            } else {
                "Move selected conversations to trash"
            },
            ..base(Command::MailboxTrashThread)
        }));
    }
    Some(float(look, bar))
}

fn float(look: Look, bar: El) -> El {
    let theme = look.theme;
    let panel = bar
        .role("toolbar")
        .label("Selected conversation actions")
        .padding(PADDING)
        .radius(PADDING + BUTTON / 2.0)
        .fill(pct(theme.popover, 0.9))
        .backdrop_blur(24.0)
        // A press beside its buttons is not one on the row beneath.
        .on_drag_any(|_, tx| tx.live_only())
        // Each button is a Tab stop, and the arrow keys move between them as well.
        .directional_focus();
    let panel = shadows(hairline(panel, theme.foreground), shadow::LG);
    let motion = look.motion.motion_tween_with(0.2, Easing::EASE_OUT);
    // What leaves has to be the element that moves: one around it would take it away at once.
    let shell = row()
        .key(BAR)
        .pin(Some(16.0), None, Some(16.0), Some(16.0))
        .justify_center();
    let moves = Transition::opacity().combined(Transition::offset(0.0, RISE));
    presence(shell, moves, motion, panel)
}

fn round(key: impl Into<String>, name: &str) -> Button {
    Button::new(key)
        .name(name)
        .variant(Variant::Ghost)
        .size(Size::IconLg)
        .corners([BUTTON / 2.0; 4])
}

fn separator(look: Look) -> El {
    el().w(1.0).h(20.0).mx(2.0).fill(look.theme.border)
}

impl Item<'_> {
    fn view(self, ui: &Ui, look: Look, layer: &mut Vec<El>) -> El {
        let theme = look.theme;
        let key = format!("bulk-{}", self.id);
        let command = self.command;
        let button = round(key.clone(), self.name)
            .disabled(self.is_disabled)
            .on_press(move |ui: &mut Ui, tx: &mut Tx| {
                if command == Command::MailboxClearSelection {
                    super::selection::uncheck(ui, tx);
                } else {
                    run(ui, command, tx);
                }
            });
        let button = if command == Command::MailboxTrashThread {
            quiet_destructive(look, button, 14.0, theme.foreground)
        } else {
            let is_star = matches!(
                self.targets.action(command),
                Some((Action::SetStarred(false), _))
            );
            let ink = match command {
                Command::MailboxToggleThreadStar if is_star => theme.mail_star,
                Command::MailboxClearSelection => theme.muted_foreground,
                _ => theme.foreground,
            };
            button.icon(self.art).icon_size(14.0).ink(ink).build(look)
        };
        Tip::new(Side::Top, self.hint)
            .command(command)
            .also(self.also)
            .on(ui, look, layer, &key, button)
    }
}
