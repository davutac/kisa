use crate::{Gallery, Page, section};
use kisa_kit::{Look, font, icons};
use rune::{El, col, icon, row, text};

pub fn page(_: &Gallery, look: Look) -> Page {
    let all = icons::lucide::ALL.iter().map(|art| {
        col()
            .w(76.0)
            .gap(6.0)
            .items_center()
            .child(icon(art, 20.0))
            .child(
                text(art.name)
                    .font(font::sized(9.0, font::leading::NORMAL))
                    .color(look.theme.muted_foreground)
                    .truncate(),
            )
    });
    let strokes = [icons::STROKE_SHELL, icons::STROKE_SIDEBAR, 2.0, 3.0]
        .map(|width| icons::stroke(&icons::lucide::INBOX, 32.0, width));
    let marks: [El; 6] = [
        icons::gmail(32.0),
        icons::icloud(look, 32.0),
        icons::outlook(32.0),
        icons::codex(look, 32.0),
        icons::claude(32.0),
        icons::opencode(look, 32.0),
    ];

    Page::plain(
        col()
            .gap(32.0)
            .child(section(
                look,
                "Providers",
                row().gap(24.0).items_center().children(marks),
            ))
            .child(section(
                look,
                "Stroke 1.65, 1.8, 2 and 3",
                row().gap(24.0).children(strokes),
            ))
            .child(section(
                look,
                "Lucide",
                row().flex_wrap().gap(12.0).children(all),
            )),
    )
}
