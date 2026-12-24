use crate::{Gallery, Page, section};
use kisa_kit::font::{self, leading, medium, semibold, sized};
use kisa_kit::{Look, font::wide};
use rune::{El, TextStyle, col, row, text};

fn sample(look: Look, name: &'static str, style: TextStyle) -> El {
    row()
        .gap(16.0)
        .items_center()
        .child(
            text(name)
                .font(font::XS)
                .color(look.theme.muted_foreground)
                .w(200.0),
        )
        .child(text("Rebrand: round two feedback 0123").font(style))
}

pub fn page(_: &Gallery, look: Look) -> Page {
    let styles = [
        ("xs", font::XS),
        ("xs/relaxed", font::XS_RELAXED),
        ("xs/relaxed medium", medium(font::XS_RELAXED)),
        ("13px/5", font::LIST),
        ("13px/5 semibold", semibold(font::LIST)),
        ("sm", font::SM),
        ("sm medium", medium(font::SM)),
        ("sm semibold tight", font::tight(semibold(font::SM))),
        ("base", font::BASE),
        ("lg semibold", semibold(font::LG)),
        ("xl semibold", semibold(font::XL)),
        (
            "10px semibold wide",
            wide(semibold(sized(10.0, leading::XS))),
        ),
        ("xs tabular", font::tabular(font::XS)),
        ("xs mono", font::XS.mono()),
    ];
    let scripts = [
        "Þetta er Tryggvia, żółć, İstanbul",
        "Привет, Мая. Ґанок, їжак",
        "Tiếng Việt: thời tiết đẹp",
    ];

    Page::plain(
        col()
            .gap(32.0)
            .child(section(
                look,
                "Styles",
                col()
                    .gap(8.0)
                    .children(styles.map(|(name, style)| sample(look, name, style))),
            ))
            .child(section(
                look,
                "Subsets",
                col()
                    .gap(8.0)
                    .children(scripts.map(|words| text(words).font(font::SM)))
                    .children(scripts.map(|words| text(words).font(font::SM.mono()))),
            )),
    )
}
