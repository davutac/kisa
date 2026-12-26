//! The open conversation's labels: its badges, the button that opens the picker, and Categorize with
//! AI.

use super::badge::Badge;
use super::badges::{Badges, visible};
use super::{categorize, picker};
use crate::data::label_names::display;
use crate::mailbox::actions::{Action, LabelChange, act};
use crate::ui::Ui;
use crate::windows::WindowId;
use kisa_contracts::{MailThread, ThreadKey};
use kisa_kit::theme::pct;
use kisa_kit::{Look, font};
use rune::{El, Tx, row, text};

/// Its key, for whoever scrolls it into view.
pub(super) const ROW: &str = "conversation-labels-row";

/// The whole row. `end` stays in view at its end while the labels scroll. The caller rounds its corners to its place among the conversation's cards.
pub fn conversation_row(
    ui: &Ui,
    win: WindowId,
    look: Look,
    thread: &MailThread,
    end: Option<El>,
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
    let labels = row()
        .key(ROW)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .items_center()
        .gap(4.0)
        .px(16.0)
        .py(12.0)
        .scroll_x()
        .children(badges)
        .children(is_empty.then(|| no_labels(look)))
        .child(picker::conversation_picker(
            ui, win, look, &key, &labels, layer,
        ))
        .child(categorize::button(ui, win, look, &key, layer));
    row()
        .w_full()
        .min_w(0.0)
        .items_center()
        .fill(look.theme.card)
        .child(labels)
        .children(end.map(|end| end.ml(8.0).mr(16.0)))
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
