//! The message a forward carries along, folded away under the reply area that forwards it. Its remote
//! images never load here.

use super::bodies::{self, BodyId, Part};
use super::body_view::body;
use super::conversation::FOLD;
use super::message::fold;
use crate::ui::Ui;
use crate::windows::WindowId;
use kisa_contracts::MessageId;
use kisa_kit::icons::lucide::ELLIPSIS;
use kisa_kit::motion::TW;
use kisa_kit::ui::button::{Button, Variant};
use kisa_kit::{Look, font};
use rune::{El, Tx, col, el, row, text};

/// Draws the button and, once pressed, the message. `id` is one of the open conversation's.
pub fn forwarded_message(ui: &Ui, win: WindowId, look: Look, id: &MessageId) -> El {
    let Some(reader) = ui.reader(win) else {
        return el();
    };
    let messages = reader.thread.iter().flat_map(|thread| &thread.messages);
    let Some(message) = messages.into_iter().find(|message| message.id == *id) else {
        return el();
    };
    let card = look.theme.card;
    let is_open = reader.bodies.is_forwarded_open(id);
    let label = if is_open {
        "Hide forwarded message"
    } else {
        "Show forwarded message"
    };
    let toggled = id.clone();
    let button = Button::icon_only("toggle-forwarded", label, &ELLIPSIS)
        .variant(Variant::Outline)
        .expanded(is_open)
        .on_press(move |ui: &mut Ui, tx: &mut Tx| {
            bodies::toggle_forwarded(ui, win, &toggled, tx);
        })
        .build(look)
        .help(label);
    let group = col()
        .w_full()
        .items_stretch()
        .child(row().w_full().px(16.0).py(8.0).fill(card).child(button));
    let slide = look.motion.css_safe(FOLD.as_secs_f32(), TW);
    let part = BodyId::new(id, Part::Forwarded);
    if !reader.bodies.is_unfolded(&part) {
        return group.child(fold(FOLDED, false, slide, None));
    }

    let ink = look.theme.foreground;
    let line = |label: &str, value: &str| {
        // The widest label sets the column.
        row()
            .w_full()
            .items_start()
            .gap(8.0)
            .child(
                text(label)
                    .font(font::medium(font::SM))
                    .color(ink)
                    .w(LABELS),
            )
            .child(
                text(value)
                    .font(font::SM)
                    .color(ink)
                    .wrap()
                    .wrap_anywhere()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0),
            )
    };
    let details = col()
        .w_full()
        .items_stretch()
        .padding(16.0)
        .fill(card)
        .child(
            text("---------- Forwarded message ---------")
                .font(font::SM)
                .color(look.theme.muted_foreground)
                .mb(8.0),
        )
        .child(line("From:", &message.from))
        .child(line("Date:", &ui.clock.dates().date_time(message.sent_at)))
        .child(line("Subject:", &message.subject))
        .child(line("To:", message.to.as_deref().unwrap_or_default()))
        .children(message.cc.as_deref().map(|cc| line("Cc:", cc)));
    let shown = col()
        .key("forwarded-message")
        .role("region")
        .label("Forwarded message")
        .w_full()
        .items_stretch()
        .gap(1.0)
        .pt(1.0)
        .child(details)
        .child(body(ui, win, look, message, &part, false));
    group.child(fold(FOLDED, is_open, slide, Some(shown)))
}

/// The key of the place the message slides open in.
const FOLDED: &str = "forwarded-fold";
/// How wide "Subject:" is at this size, rounded up.
const LABELS: f32 = 56.0;
