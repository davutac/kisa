//! Badges and the count pill.

use crate::font;
use crate::icons;
use crate::look::Look;
use crate::theme::pct;
use crate::ui::surface::field_fill;
use rune::{Color, El, Icon, TextStyle, row, text};

/// `text-[0.625rem] font-medium`.
const SMALL: TextStyle = font::medium(font::sized(10.0, font::leading::RELAXED));

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BadgeVariant {
    #[default]
    Default,
    Secondary,
    Destructive,
    Outline,
    Ghost,
}

/// A badge, with an icon before its text if given.
pub fn badge(
    look: Look,
    variant: BadgeVariant,
    icon: Option<&'static Icon>,
    label: impl Into<String>,
) -> El {
    let theme = look.theme;
    let (fill, ink) = match variant {
        BadgeVariant::Default => (theme.primary, theme.primary_foreground),
        BadgeVariant::Secondary => (theme.secondary, theme.secondary_foreground),
        BadgeVariant::Destructive => (
            pct(theme.destructive, theme.pick(0.1, 0.2)),
            theme.destructive,
        ),
        BadgeVariant::Outline => (field_fill(look), theme.foreground),
        BadgeVariant::Ghost => (Color::TRANSPARENT, theme.foreground),
    };
    let face = row()
        .h(20.0)
        .radius(10.0)
        .items_center()
        .gap(4.0)
        .pl(if icon.is_some() { 7.0 } else { 9.0 })
        .pr(9.0)
        .fill(fill);
    let face = match icon {
        Some(art) => face.child(icons::stroke(art, 10.0, 2.0).color(ink)),
        None => face,
    };
    face.child(text(label.into()).font(SMALL).color(ink))
}

/// `variant="count"`: the small number beside a tab or a filter.
pub fn count(look: Look, number: impl Into<String>) -> El {
    let theme = look.theme;
    row()
        .h(16.0)
        .min_w(16.0)
        .px(5.0)
        .radius(8.0)
        .items_center()
        .justify_center()
        .fill(pct(theme.foreground, 0.1))
        .child(
            text(number.into())
                .font(font::tabular(SMALL))
                .color(pct(theme.foreground, 0.8)),
        )
}
