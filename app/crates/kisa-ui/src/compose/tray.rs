//! The files beside a text, each with a way to take it out again.

use super::files;
use super::letter::{Message, Place, letter};
use crate::ui::Ui;
use kisa_contracts::DraftAttachment;
use kisa_kit::icons;
use kisa_kit::icons::lucide::{PAPERCLIP, X};
use kisa_kit::island::presence;
use kisa_kit::motion::secs;
use kisa_kit::paint::radius;
use kisa_kit::theme::pct;
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::{Look, font};
use rune::{El, ScrollSpec, Transition, Tx, col, el, row, text};

/// `max-h-26`: three lines and a little of the next one.
const HIGHEST: f32 = 104.0;

/// `None` while there are no files. It comes with the first and goes with the last, whole: its place in
/// the form is what opens and closes then.
pub(super) fn tray(ui: &Ui, look: Look, message: Message) -> Option<El> {
    let place = Place::from(message);
    let files = &letter(ui, place)?.files;
    files.attached().next()?;
    let pills = files.attached().map(|file| pill(look, message, file));
    Some(
        col()
            .key(place.key("attachments"))
            .role("region")
            .label("Attachments")
            .max_h(HIGHEST)
            .scroll(ScrollSpec::default())
            .items_stretch()
            .child(
                row()
                    .flex_wrap()
                    .gap(6.0)
                    .px(16.0)
                    .py(8.0)
                    .mount_whole()
                    .children(pills),
            ),
    )
}

/// How the pills of the tray and the drafts of the clean-up strip come and go: `x: -4`, 96 %.
pub(super) fn coming_and_going(look: Look, key: String, content: El) -> El {
    let curve = look.motion.motion_tween(secs::ROW_FADE);
    let away = Transition::scale(0.96)
        .combined(Transition::offset(-4.0, 0.0))
        .combined(Transition::opacity());
    let shell = el().key(key).min_w(0.0).shrink().frame_motion(curve);
    presence(shell, away, curve, content)
}

fn pill(look: Look, message: Message, file: &DraftAttachment) -> El {
    let theme = look.theme;
    let ink = pct(theme.foreground, 0.8);
    let id = file.id.clone();
    let remove = Button::new(Place::from(message).key(&format!("remove-{id}")))
        .name(format!("Remove {}", file.filename))
        .variant(Variant::Ghost)
        .size(Size::IconXs)
        .height(16.0)
        .icon(&X)
        .icon_size(10.0)
        .ink(ink)
        .on_press(move |ui: &mut Ui, tx: &mut Tx| files::remove(ui, message, &id, tx))
        .build(look)
        .w(16.0);
    let size = row()
        .items_center()
        .gap(6.0)
        .child(el().size(1.0, 13.33).fill(theme.border))
        .child(
            text(size_label(file.size))
                .font(font::tabular(font::semibold(font::px(10.0, 13.33))))
                .color(theme.muted_foreground),
        );
    let face = row()
        .h(24.0)
        .max_w(256.0)
        .min_w(0.0)
        .items_center()
        .gap(6.0)
        .pl(8.0)
        .pr(4.0)
        .radius(radius::SM)
        .fill(theme.card)
        .border(1.0, theme.border)
        .child(icons::stroke(&PAPERCLIP, 12.0, 2.0).color(ink))
        .child(
            text(file.filename.as_str())
                .font(font::medium(font::XS))
                .color(ink)
                .truncate()
                .shrink()
                .min_w(0.0)
                .help_when_truncated(file.filename.as_str()),
        )
        .child(size)
        .child(remove);
    coming_and_going(look, format!("pill-{}", file.id), face)
}

fn size_label(bytes: u64) -> String {
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    if bytes < 1_000_000 {
        return format!("{} KB", bytes.div_ceil(1000));
    }
    #[expect(clippy::cast_precision_loss, reason = "it is shown with one decimal")]
    let megabytes = bytes as f64 / 1_000_000.0;
    format!("{megabytes:.1} MB")
}
