//! Says that the accounts' mail is still being indexed, and how far that is. It stands in the
//! titlebar rather than the sidebar, so that hiding the sidebar never hides it, and only while the
//! work runs.

use super::tip::Tip;
use crate::data::index::format_remaining;
use crate::ui::Ui;
use kisa_contracts::{IndexProgress, IndexStatus};
use kisa_kit::theme::pct;
use kisa_kit::ui::button::{Button, Variant};
use kisa_kit::ui::progress::progress_ring;
use kisa_kit::{Look, font};
use kisa_shared::index_progress::{index_ratio, overall_index_ratio};
use rune::{El, Side, col, el, row, text};

const KEY: &str = "index-progress";
const NAME: &str = "Indexing mail";
const TIP_WIDTH: f32 = 352.0;
const TIP_INSIDE: f32 = TIP_WIDTH - 24.0;

fn running(ui: &Ui) -> impl Iterator<Item = &IndexProgress> {
    ui.data
        .index
        .all()
        .iter()
        .filter(|progress| progress.status == IndexStatus::Running)
}

#[expect(clippy::cast_possible_truncation, reason = "a share from 0 to 1")]
pub fn index_button(ui: &Ui, look: Look, layer: &mut Vec<El>) -> Option<El> {
    running(ui).next()?;
    let theme = look.theme;
    let share = overall_index_ratio(running(ui));
    let label = share.map_or_else(|| "Indexing".to_owned(), percent);
    let curve = look.motion.css_transition(kisa_kit::motion::secs::DEFAULT);
    let button = Button::new(KEY)
        .name(NAME)
        .variant(Variant::Ghost)
        .px(8.0)
        .gap(6.0)
        .start(progress_ring(
            look,
            NAME,
            share.map(|share| share as f32),
            16.0,
            theme.foreground,
        ))
        .child(
            text(label)
                .font(font::tabular(font::medium(font::XS)))
                .color(theme.foreground)
                .group_color(theme.foreground)
                .group_motion(curve, curve),
        )
        .build(look);
    let tip = Tip::own(Side::Bottom, TIP_WIDTH, details);
    Some(tip.on(ui, look, layer, KEY, button))
}

fn percent(share: f64) -> String {
    format!("{:.0}%", (share * 100.0).round())
}

/// How far each account is.
fn details(ui: &Ui, look: Look) -> El {
    let ink = look.theme.background;
    let accounts = running(ui).map(|progress| account(ui, look, progress));
    col()
        .px(12.0)
        .py(10.0)
        .gap(12.0)
        .items_start()
        .child(
            text("Indexing your mail")
                .font(font::medium(font::XS))
                .color(ink),
        )
        .child(
            col()
                .w(TIP_INSIDE)
                .gap(10.0)
                .items_stretch()
                .children(accounts),
        )
        .child(
            text(
                "Updating local mail and search. After the complete scan, mail removed from the \
                 server is cleared locally. You can keep reading while this runs.",
            )
            .font(font::XS)
            .color(pct(ink, 0.6))
            .w(TIP_INSIDE)
            .wrap(),
        )
}

#[expect(clippy::cast_possible_truncation, reason = "a share from 0 to 1")]
fn account(ui: &Ui, look: Look, progress: &IndexProgress) -> El {
    let ink = look.theme.background;
    let quiet = |words: String| text(words).font(font::XS).color(pct(ink, 0.6));
    let locale = ui.clock.locale();
    let share = index_ratio(progress);

    let mut left = share.map(percent).unwrap_or_default();
    if let Some(remaining) = ui.data.index.remaining(&progress.account_id) {
        left.push_str(" · ");
        left.push_str(&format_remaining(remaining));
    }
    let messages = match progress.estimated_messages {
        Some(estimate) if estimate > 0 => format!(
            "{} / ~{} emails indexed",
            locale.number(progress.indexed_messages),
            locale.number(estimate)
        ),
        _ => "Checking the mailbox total…".to_owned(),
    };
    let mut threads = format!(
        "{} conversations checked",
        locale.number(progress.indexed_threads)
    );
    if let Some(oldest) = progress.oldest_indexed_at {
        threads.push_str(" · back to ");
        threads.push_str(&ui.clock.dates().month(oldest));
    }

    let filled = TIP_INSIDE * share.unwrap_or(0.0) as f32;
    let bar = el()
        .w(TIP_INSIDE)
        .h(2.0)
        .clip_rounded(1.0)
        .fill(pct(ink, 0.2))
        .child(el().size(filled, 2.0).radius(1.0).fill(ink))
        .a11y_hidden();
    let head = row()
        .w_full()
        .gap(12.0)
        .items_center()
        .child(
            text(progress.account_id.as_str().to_owned())
                .font(font::XS)
                .color(ink)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .child(quiet(left).font(font::tabular(font::XS)));
    col()
        .w_full()
        .gap(4.0)
        .items_stretch()
        .child(head)
        .child(bar)
        .child(quiet(messages))
        .child(quiet(threads))
}
