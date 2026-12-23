//! The centred tile, title and line that the splash and the closing overlay
//! share: `components/ui/empty.tsx` as both of them set it.

use kisa_kit::paint::radius;
use kisa_kit::{Look, font};
use rune::{Align, El, LiveRegion, col, el, row, text};

pub(super) struct Notice<'a> {
    pub picture: El,
    pub title: &'a str,
    pub description: &'a str,
    pub how: LiveRegion,
}

/// Fills the window. `below` goes under the text.
pub(super) fn notice(look: Look, notice: Notice<'_>, below: Option<El>) -> El {
    let theme = look.theme;
    let words = col()
        .role("status")
        .live_region(notice.how)
        .max_w(272.0)
        .items_center()
        .gap(6.0)
        .child(
            text(notice.title.to_owned())
                .font(font::tight(font::medium(font::SM)))
                .color(theme.foreground)
                .wrap()
                .align(Align::Center),
        )
        .child(
            text(notice.description.to_owned())
                .font(font::px(12.0, 20.0))
                .color(theme.muted_foreground)
                .wrap()
                .align(Align::Center),
        );

    row()
        .w_full()
        .h_full()
        .center()
        .px(24.0)
        .fill(theme.background)
        .child(
            col()
                .w_full()
                .max_w(320.0)
                .items_center()
                .gap(20.0)
                .padding(24.0)
                .child(
                    el().size(32.0, 32.0)
                        .mb(8.0)
                        .center()
                        .radius(radius::MD)
                        .fill(theme.muted)
                        .child(notice.picture.color(theme.foreground)),
                )
                .child(words)
                .children(below),
        )
}
