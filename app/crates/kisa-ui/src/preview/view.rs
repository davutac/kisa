//! The attachment window as it looks.

use super::classic_bar::LANE;
use super::pages::{GAP, NEAR, Pages};
use super::state::{Content, Preview};
use kisa_kit::icons::lucide::{DOWNLOAD, FILE_WARNING};
use kisa_kit::paint::{shadow, shadows};
use kisa_kit::spinner::spinner;
use kisa_kit::ui::button::{Button, Variant};
use kisa_kit::ui::scroll_area::{BarLook, scroll_area};
use kisa_kit::{Look, font};
use rune::{
    Align, Color, El, IntersectionSpec, LiveRegion, ScrollSpec, Tx, col, el, icon, row, text,
};

const TITLEBAR: f32 = 42.0;
/// Clear of the window's own controls: the traffic lights on macOS.
const LEADING: f32 = if cfg!(target_os = "macos") { 96.0 } else { 8.0 };
const SCROLLER: &str = "preview-scroll";

/// Fills its window. `classic_bars` says whether the system keeps scroll bars
/// in view beside the content (`!cx.overlay_scroll_bars()`).
pub fn view<S: 'static>(
    state: &Preview,
    lens: impl Fn(&mut S) -> &mut Preview + Clone + 'static,
    look: Look,
    classic_bars: bool,
) -> El {
    let sized = lens.clone();
    let gutter = if classic_bars { LANE } else { 0.0 };
    col()
        .key("attachment-preview")
        .role("main")
        .w_full()
        .h_full()
        .fill(look.theme.background)
        .child(titlebar(state, lens.clone(), look))
        .child(
            col()
                // Read again when the system's scroll bars change.
                .key(if classic_bars {
                    "content-classic"
                } else {
                    "content"
                })
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .on_layout_tx(move |s: &mut S, [_, _, width, height], tx: &mut Tx| {
                    sized(s).resized((width, height), gutter, tx);
                })
                .child(content(state, lens, look, classic_bars)),
        )
}

fn titlebar<S: 'static>(
    state: &Preview,
    lens: impl Fn(&mut S) -> &mut Preview + 'static,
    look: Look,
) -> El {
    let theme = look.theme;
    let name = state
        .file
        .as_ref()
        .map_or("Attachment preview", |file| file.name.as_str());
    let mut title = row().w_full().min_w(0.0).items_center().gap(8.0).child(
        text(name.to_owned())
            .font(font::medium(font::XS))
            .color(theme.foreground)
            .truncate()
            .shrink()
            .min_w(0.0)
            .role("heading"),
    );
    let small = font::px(10.0, 15.0);
    let mut lines = col().grow(1.0).min_w(0.0);
    match (&state.save_error, &state.file) {
        (Some(error), _) => {
            lines = lines.child(title).child(
                text(error.message().to_owned())
                    .font(small)
                    .color(theme.destructive)
                    .truncate()
                    .role("alert")
                    .live_region(LiveRegion::Assertive),
            );
        }
        (None, Some(file)) => {
            title = title.child(
                text(file.size.clone())
                    .font(small)
                    .color(theme.muted_foreground),
            );
            lines = lines.child(title);
        }
        (None, None) => lines = lines.child(title),
    }

    let download = Button::new("preview-download")
        .variant(Variant::Secondary)
        .label("Download")
        .disabled(state.file.is_none() || state.saving)
        .on_press(move |s: &mut S, tx: &mut Tx| lens(s).save(tx));
    let download = if state.saving {
        // The spinner is no inline-start icon, so the button keeps its padding.
        download
            .start(spinner(look, 16.0).color(theme.secondary_foreground))
            .px(8.0)
    } else {
        download.icon(&DOWNLOAD)
    };

    row()
        .role("banner")
        .w_full()
        .h(TITLEBAR)
        .items_center()
        .gap(8.0)
        .pl(LEADING)
        .pr(8.0)
        .window_drag()
        .child(lines)
        .child(download.build(look).no_window_drag())
}

fn content<S: 'static>(
    state: &Preview,
    lens: impl Fn(&mut S) -> &mut Preview + Clone + 'static,
    look: Look,
    classic_bars: bool,
) -> El {
    let width = state.content_width();
    let shown = match &state.content {
        Content::Loading => return pending(look, "Opening the envelope…"),
        Content::Pdf(None) => return pending(look, "Preparing PDF…"),
        Content::Failed(error) => return failure(look, error.message()).h_full(),
        Content::Unshowable(message) => return failure(look, message).h_full(),
        Content::Image(picture) if !picture.ready => return el(),
        Content::Image(picture) => el()
            .w(width)
            .h(picture.height(width))
            .pixels(picture.image.pixels())
            .role("img")
            .label(state.file.as_ref().map_or("", |file| file.name.as_str())),
        Content::Pdf(Some(pages)) => col()
            .w(width)
            .min_h(state.viewport.1)
            .gap(GAP)
            .fill(Color::BLACK.alpha(0.2))
            .children(
                (0..pages.pages.len()).map(|index| page(pages, index, width, lens.clone(), look)),
            ),
    };

    let scroller = col()
        .key(SCROLLER)
        .scroll(ScrollSpec::default())
        .child(shown);
    if !classic_bars {
        return scroll_area(look, SCROLLER, &state.bar, BarLook::Plain, scroller).grow(1.0);
    }
    let follow = state.classic_bar.clone();
    let scroller = scroller
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .chain_scroll_offset(move |at| follow.follow(at));
    row()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .items_stretch()
        .child(scroller)
        .children(
            state
                .overflows()
                .then(|| state.classic_bar.view(look, SCROLLER)),
        )
}

fn page<S: 'static>(
    pages: &Pages,
    index: usize,
    width: f32,
    lens: impl Fn(&mut S) -> &mut Preview + 'static,
    look: Look,
) -> El {
    let page = &pages.pages[index];
    let number = index + 1;
    let height = pages.height(index, width);
    let near = IntersectionSpec::new()
        .root(SCROLLER)
        .root_margin([NEAR, 0.0, NEAR, 0.0]);
    let section = col()
        .key(format!("page-{number}"))
        .role("region")
        .label(format!("Page {number}"))
        .w_full()
        .min_h(height)
        .on_intersection(near, move |s: &mut S, entry, tx: &mut Tx| {
            lens(s).page_near(index, entry.is_intersecting, tx);
        });
    if page.failed {
        return section.child(failure(
            look,
            &format!("Page {number} could not be displayed."),
        ));
    }
    section.children(page.picture.as_ref().map(|picture| {
        let sheet = el()
            .w_full()
            .h(height)
            .fill(Color::WHITE)
            .pixels(picture)
            .a11y_hidden();
        shadows(sheet, shadow::LG)
    }))
}

fn pending(look: Look, label: &str) -> El {
    let theme = look.theme;
    row()
        .w_full()
        .grow(1.0)
        .center()
        .gap(8.0)
        .live_region(LiveRegion::Polite)
        .child(spinner(look, 16.0).color(theme.muted_foreground))
        .child(
            text(label.to_owned())
                .font(font::SM)
                .color(theme.muted_foreground),
        )
}

fn failure(look: Look, message: &str) -> El {
    let theme = look.theme;
    col()
        .w_full()
        .items_center()
        .justify_center()
        .gap(12.0)
        .padding(32.0)
        .child(
            icon(&FILE_WARNING, 32.0)
                .color(theme.muted_foreground)
                .a11y_hidden(),
        )
        .child(
            text(message.to_owned())
                .font(font::SM)
                .color(theme.muted_foreground)
                .wrap()
                .align(Align::Center),
        )
}
