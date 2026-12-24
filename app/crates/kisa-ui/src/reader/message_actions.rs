//! Reply, Reply all and Forward, under the last message. They are about the selected one.

use super::address;
use super::commands;
use crate::hotkeys::{self, Command};
use crate::ui::Ui;
use crate::windows::WindowId;
use kisa_contracts::ReplyAction;
use kisa_kit::Look;
use kisa_kit::icons::lucide::{FORWARD, REPLY, REPLY_ALL};
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::kbd::kbd_group;
use rune::{El, Icon, Tx, row};

pub fn message_actions(ui: &Ui, win: WindowId, look: Look) -> Option<El> {
    let target = address::parse(&commands::selected(ui, win)?.from).label();
    let reply_all = commands::can_reply_to_all(ui, win);
    let action = |command: Command, action: ReplyAction, label: &str, art: &'static Icon| {
        let mut button = Button::new(format!("message-{label}"))
            .variant(Variant::Secondary)
            .size(Size::Lg)
            .corners([16.0; 4])
            .icon(art)
            .label(label)
            .on_press(move |ui: &mut Ui, tx: &mut Tx| commands::reply(ui, win, action, tx));
        // There is room for one. The tooltip has them all.
        if let Some(keys) = hotkeys::hint(ui, command).into_iter().next() {
            button = button.end(kbd_group(look, [keys]).ml(8.0));
        }
        button
            .build(look)
            .border(1.0, look.theme.border)
            .help(hotkeys::title(ui, command, label))
    };
    Some(
        row()
            .key("message-actions")
            .role("group")
            .label(format!("Actions for {target}"))
            .mt(12.0)
            .w_full()
            .min_w(0.0)
            .flex_wrap()
            .items_center()
            .gap(8.0)
            .child(action(
                Command::ThreadReplyToMessage,
                ReplyAction::Reply,
                "Reply",
                &REPLY,
            ))
            .children(reply_all.then(|| {
                action(
                    Command::ThreadReplyAllToMessage,
                    ReplyAction::ReplyAll,
                    "Reply all",
                    &REPLY_ALL,
                )
            }))
            .child(action(
                Command::ThreadForwardMessage,
                ReplyAction::Forward,
                "Forward",
                &FORWARD,
            )),
    )
}
