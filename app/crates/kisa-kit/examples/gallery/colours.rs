use crate::{Gallery, Page, section};
use kisa_kit::paint::{hairline, radius, shadow, shadows};
use kisa_kit::{Look, font, theme};
use rune::{Color, El, Shadow, col, el, row, text};

fn swatch(look: Look, name: &'static str, color: Color) -> El {
    col()
        .w(128.0)
        .gap(6.0)
        .child(
            el().h(48.0)
                .radius(radius::MD)
                .fill(color)
                .border(1.0, look.theme.border),
        )
        .child(text(name).font(font::XS).color(look.theme.muted_foreground))
}

fn surface(look: Look, name: &'static str, round: f32, layers: &'static [Shadow]) -> El {
    let card = col()
        .size(128.0, 72.0)
        .center()
        .radius(round)
        .fill(look.theme.card)
        .child(text(name).font(font::XS));
    hairline(shadows(card, layers), look.theme.foreground)
}

pub fn page(_: &Gallery, look: Look) -> Page {
    let t = look.theme;
    let tokens = [
        ("background", t.background),
        ("foreground", t.foreground),
        ("card", t.card),
        ("popover", t.popover),
        ("primary", t.primary),
        ("primary-foreground", t.primary_foreground),
        ("secondary", t.secondary),
        ("muted", t.muted),
        ("muted-foreground", t.muted_foreground),
        ("accent", t.accent),
        ("unread", t.unread),
        ("mail-star", t.mail_star),
        ("destructive", t.destructive),
        ("border", t.border),
        ("input", t.input),
        ("ring", t.ring),
        ("sidebar-foreground", t.sidebar_foreground),
        ("sidebar-primary", t.sidebar_primary),
        ("sidebar-accent", t.sidebar_accent),
        ("sidebar-border", t.sidebar_border),
        ("emerald-500", theme::emerald_500()),
        ("amber-500", theme::amber_500()),
    ];
    let surfaces = [
        ("sm, xs", radius::SM, shadow::XS),
        ("md, sm", radius::MD, shadow::SM),
        ("lg, md", radius::LG, shadow::MD),
        ("xl, lg", radius::XL, shadow::LG),
        ("2xl, 2xl", radius::XL2, shadow::XL2),
    ];

    Page::plain(
        col()
            .gap(32.0)
            .child(section(
                look,
                "Tokens",
                row()
                    .flex_wrap()
                    .gap(16.0)
                    .children(tokens.map(|(name, color)| swatch(look, name, color))),
            ))
            .child(section(
                look,
                "Radius and shadow, with the hairline",
                row()
                    .flex_wrap()
                    .gap(24.0)
                    .children(surfaces.map(|(name, r, layers)| surface(look, name, r, layers))),
            )),
    )
}
