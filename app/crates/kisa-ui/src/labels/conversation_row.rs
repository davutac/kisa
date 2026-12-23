//! The open conversation's labels: its badges, the button that opens the picker, and Categorize with
//! AI.

use super::badge::Badge;
use super::badges::{Badges, visible};
use super::{categorize, picker};
use crate::data::label_names::display;
use crate::hotkeys::{self, Command};
use crate::mailbox::actions::{Action, LabelChange, act};
use crate::shell::tip::Tip;
use crate::ui::Ui;
use crate::windows::{MAIN, WindowId};
use kisa_contracts::{MailThread, ThreadKey};
use kisa_kit::theme::pct;
use kisa_kit::{Look, font};
use rune::{El, Side, Tx, row, text};

/// Its key, for whoever scrolls it into view.
pub(super) const ROW: &str = "conversation-labels-row";

/// The whole row. The caller rounds its corners to its place among the conversation's cards.
pub fn conversation_row(
    ui: &Ui,
    win: WindowId,
    look: Look,
    thread: &MailThread,
    layer: &mut Vec<El>,
) -> El {
    let key = ThreadKey {
        account_id: thread.account_id.clone(),
        thread_id: thread.thread_id.clone(),
    };
    let (labels, _) = ui.data.pending.open_thread(thread);
    let shown = visible(
        ui,
        &Badges {
            key: ROW,
            account_id: &key.account_id,
            labels: &labels,
            omit: None,
        },
    );
    let is_empty = shown.is_empty();
    let badges = shown.into_iter().map(|name| {
        let label = ui.data.labels.of_user(&key.account_id);
        let label = label.filter(|label| label.name == name).last();
        let words = display(&name);
        let badge = Badge::new(format!("{ROW}-{name}"), words)
            .color(ui.data.labels.color(&key.account_id, &name));
        let badge = match label {
            None => badge,
            Some(label) => {
                let (thread, id, name) = (key.clone(), label.id.clone(), label.name.clone());
                badge.on_remove(
                    format!("Remove {words}"),
                    move |ui: &mut Ui, tx: &mut Tx| {
                        let change = LabelChange {
                            applied: false,
                            id: id.clone(),
                            name: name.clone(),
                        };
                        act(ui, win, Action::SetLabel(change), thread.clone(), tx);
                    },
                )
            }
        };
        badge.build(ui, win, look)
    });
    row()
        .key(ROW)
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(4.0)
        .px(16.0)
        .py(12.0)
        .fill(look.theme.card)
        .scroll_x()
        .children(badges)
        .children(is_empty.then(|| no_labels(look)))
        .child(picker::conversation_picker(
            ui, win, look, &key, &labels, layer,
        ))
        .child(categorize::button(ui, win, look, &key, layer))
}

fn no_labels(look: Look) -> El {
    let ink = look.theme.muted_foreground;
    row()
        .h(20.0)
        .px(8.0)
        .radius(10.0)
        .items_center()
        .border(1.0, pct(ink, 0.3))
        .border_dash(3.0, 3.0)
        .child(text("No labels").font(font::medium(font::XS)).color(ink))
}

/// A tooltip under a button. The shell's own exist in the main window only.
#[expect(
    clippy::too_many_arguments,
    reason = "a control, its place and its words"
)]
pub(super) fn tip(
    ui: &Ui,
    win: WindowId,
    look: Look,
    layer: &mut Vec<El>,
    key: &str,
    control: El,
    words: &str,
    command: Option<Command>,
) -> El {
    if win == MAIN {
        let mut tip = Tip::new(Side::Bottom, words);
        if let Some(command) = command {
            tip = tip.command(command);
        }
        return tip.on(ui, look, layer, key, control);
    }
    let control = match command {
        Some(command) => hotkeys::help(ui, control, words, command, None),
        None => control.help(words),
    };
    control.help_side(Side::Bottom)
}
