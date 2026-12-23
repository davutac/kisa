//! The settings pages' sections: a title, and a card of rows below it.

use crate::font;
use crate::look::Look;
use crate::motion::secs;
use crate::paint::radius;
use crate::theme::pct;
use rune::{El, col, el, row, text};

const SPACE: f32 = 32.0;
const ROW_PADDING: f32 = 14.0;

/// A page's sections, centred at the width that still reads well.
pub fn settings_page(sections: impl IntoIterator<Item = El>) -> El {
    row().w_full().justify_center().child(
        col()
            .items_stretch()
            .grow(1.0)
            .max_w(768.0)
            .min_w(0.0)
            .gap(SPACE)
            .children(sections),
    )
}

/// `body` is most often [`settings_rows`].
pub fn settings_section(look: Look, title: &str, description: Option<&str>, body: El) -> El {
    let theme = look.theme;
    let mut header = col().items_stretch().gap(4.0).child(
        text(title.to_owned())
            .font(font::semibold(font::SM))
            .color(theme.foreground)
            .wrap()
            .pl(20.0)
            .role("heading")
            .level(3),
    );
    if let Some(description) = description {
        header = header.child(
            text(description.to_owned())
                .font(font::SM)
                .color(theme.muted_foreground)
                .wrap()
                .max_w(672.0),
        );
    }
    col()
        .items_stretch()
        .w_full()
        .gap(12.0)
        .role("region")
        .label(title.to_owned())
        .child(header)
        .child(body)
}

/// The bordered card, with a line between its [`SettingsRow`]s.
pub fn settings_rows(look: Look, rows: impl IntoIterator<Item = El>) -> El {
    let theme = look.theme;
    let mut card = col()
        .items_stretch()
        .w_full()
        .role("list")
        .radius(radius::XL)
        .clip_rounded(radius::XL)
        .fill(theme.card)
        .border(1.0, theme.border)
        .padding(1.0);
    let mut rows = rows.into_iter().peekable();
    while let Some(row) = rows.next() {
        // The line belongs to the row above it, and counts in its height.
        card = card.child(if rows.peek().is_none() {
            row
        } else {
            row.pb(ROW_PADDING + 1.0).child(
                el().pin(Some(0.0), None, Some(0.0), Some(0.0))
                    .h(1.0)
                    .fill(theme.border)
                    .inert(),
            )
        });
    }
    card
}

/// One setting: what it is, and its control on the right.
#[derive(Default)]
pub struct SettingsRow {
    title: Option<El>,
    description: Option<El>,
    extra: Vec<El>,
    actions: Vec<El>,
    stacked: bool,
    highlighted: bool,
    interactive: bool,
}

impl SettingsRow {
    pub fn new(look: Look, title: &str) -> Self {
        Self {
            title: Some(
                text(title.to_owned())
                    .font(font::medium(font::sized(14.0, font::leading::SNUG)))
                    .color(look.theme.card_foreground)
                    .wrap(),
            ),
            ..Self::default()
        }
    }

    pub fn description(mut self, look: Look, description: &str) -> Self {
        self.description = Some(
            text(description.to_owned())
                .font(font::sized(14.0, font::leading::SNUG))
                .color(look.theme.muted_foreground)
                .wrap(),
        );
        self
    }

    /// Under the description.
    pub fn child(mut self, child: El) -> Self {
        self.extra.push(child);
        self
    }

    pub fn action(mut self, control: El) -> Self {
        self.actions.push(control);
        self
    }

    /// The control under the text instead of beside it.
    pub fn stacked(mut self) -> Self {
        self.stacked = true;
        self
    }

    /// Lit for a moment when a search led here.
    pub fn highlighted(mut self, on: bool) -> Self {
        self.highlighted = on;
        self
    }

    /// The row itself is a control: the caller adds the role, the press and
    /// the name to what `build` returns.
    pub fn interactive(mut self) -> Self {
        self.interactive = true;
        self
    }

    pub fn build(self, look: Look) -> El {
        let theme = look.theme;
        let content = col()
            .items_stretch()
            .grow(1.0)
            .shrink()
            .flex_basis(0.0)
            .min_w(0.0)
            .gap(4.0)
            .children(self.title)
            .children(self.description)
            .children(self.extra);
        let side = if self.stacked {
            col().items_stretch().gap(12.0)
        } else {
            row().items_center().justify_between().gap(24.0)
        };
        let mut line = side
            .w_full()
            .min_h(64.0)
            .px(if look.md { 20.0 } else { 16.0 })
            .py(ROW_PADDING)
            .role("listitem");
        if self.interactive {
            let curve = look.motion.css_transition(0.3);
            line = line
                .hover_fill(pct(theme.muted, 0.4))
                .hover_motion(curve, curve)
                .focus_ring(2.0, 0.0, theme.ring);
        }
        line = line.child(crate::island::shown(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .fill(theme.muted)
                .inert(),
            self.highlighted,
            look.motion.css_transition(2.0 * secs::DEFAULT),
        ));
        let mut line = line.child(content);
        if !self.actions.is_empty() {
            line = line.child(row().items_center().gap(8.0).children(self.actions));
        }
        line
    }
}
