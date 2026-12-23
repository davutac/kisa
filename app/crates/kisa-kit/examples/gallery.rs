//! Everything in the kit, to look at and to try:
//!
//!   cargo run -p kisa-kit --example gallery
//!   cargo run -p kisa-kit --example gallery -- --snap out.png --scene type-dark --size 900x1400 --scale 2
//!
//! To add a component, write `gallery/<name>.rs` with a `pub fn page`, list it
//! in `PAGES`, and add its two scenes. Its state goes in a field of `Gallery`.

#[path = "gallery/colours.rs"]
mod colours;
#[path = "gallery/controls.rs"]
mod controls;
#[path = "gallery/dialogs.rs"]
mod dialogs;
#[path = "gallery/icons.rs"]
mod icon_page;
#[path = "gallery/lists.rs"]
mod lists;
#[path = "gallery/motion.rs"]
mod motion_page;
#[path = "gallery/popups.rs"]
mod popups;
#[path = "gallery/type_page.rs"]
mod type_page;

use kisa_kit::island::shown;
use kisa_kit::motion::secs;
use kisa_kit::paint::radius;
use kisa_kit::scroll_fade::{EdgeFades, FadeSize, scroll_fade_y};
use kisa_kit::ui::button::{Button, Variant};
use kisa_kit::ui::scroll_area::{BarLook, ScrollBar, scroll_area};
use kisa_kit::{Look, font, fonts, window_root};
use rune::{App, AppSpec, ColorScheme, Cx, El, Key, ScrollSpec, col, el, row, text};

pub struct Gallery {
    scheme: ColorScheme,
    animations: bool,
    page: usize,
    fades: EdgeFades,
    bar: ScrollBar,
    motion: motion_page::State,
    controls: controls::State,
    popups: popups::State,
    lists: lists::State,
    dialogs: dialogs::State,
}

impl Default for Gallery {
    fn default() -> Self {
        Self {
            scheme: ColorScheme::Dark,
            animations: true,
            page: 0,
            fades: EdgeFades::default(),
            bar: ScrollBar::default(),
            motion: motion_page::State::default(),
            controls: controls::State::default(),
            popups: popups::State::default(),
            lists: lists::State::default(),
            dialogs: dialogs::State::default(),
        }
    }
}

/// A page's rows, and what it lays over the window.
pub struct Page {
    pub content: El,
    pub overlays: Vec<El>,
}

impl Page {
    pub fn plain(content: El) -> Self {
        Self {
            content,
            overlays: Vec::new(),
        }
    }
}

type Draw = fn(&Gallery, Look) -> Page;

const PAGES: &[(&str, Draw)] = &[
    ("Colours", colours::page),
    ("Type", type_page::page),
    ("Icons", icon_page::page),
    ("Motion", motion_page::page),
    ("Controls", controls::page),
    ("Popups", popups::page),
    ("Lists", lists::page),
    ("Dialogs", dialogs::page),
];

/// A titled part of a page.
pub fn section(look: Look, title: &'static str, content: El) -> El {
    col()
        .gap(12.0)
        .child(
            text(title)
                .font(font::semibold(font::SM))
                .color(look.theme.foreground),
        )
        .child(content)
}

fn tab(look: Look, place: usize, name: &'static str, current: bool) -> El {
    let theme = look.theme;
    el().key(name)
        .h(32.0)
        .radius(radius::MD)
        .role("button")
        .on_press(move |g: &mut Gallery| g.page = place)
        .child(shown(
            el().absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .radius(radius::MD)
                .fill(theme.sidebar_accent),
            current,
            look.motion.css_transition(secs::DEFAULT),
        ))
        .child(row().h_full().items_center().px(12.0).child(
            text(name).font(font::medium(font::SM)).color(if current {
                theme.foreground
            } else {
                theme.muted_foreground
            }),
        ))
}

fn view(gallery: &Gallery, cx: &mut Cx<Gallery>) -> El {
    let look = Look::read(cx, gallery.scheme, gallery.animations);
    let (_, draw) = PAGES[gallery.page.min(PAGES.len() - 1)];
    let Page { content, overlays } = draw(gallery, look);

    let tabs = PAGES
        .iter()
        .enumerate()
        .map(|(place, (name, _))| tab(look, place, name, place == gallery.page));
    let next_scheme = if look.theme.dark {
        ColorScheme::Light
    } else {
        ColorScheme::Dark
    };
    let bar = row()
        .h(48.0)
        .px(16.0)
        .gap(4.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], look.theme.border)
        .children(tabs)
        .child(el().grow(1.0))
        .child(
            Button::new("scheme")
                .label("Light or dark")
                .variant(Variant::Secondary)
                .on_press(move |g: &mut Gallery| g.scheme = next_scheme)
                .build(look)
                .help("Change colours")
                .help_keys(["⌘", "K"]),
        )
        .child(
            Button::new("animations")
                .label(if gallery.animations {
                    "Animations on"
                } else {
                    "Animations off"
                })
                .variant(Variant::Secondary)
                .on_press(|g: &mut Gallery| g.animations = !g.animations)
                .build(look),
        );
    let page = PAGES[gallery.page.min(PAGES.len() - 1)].0;
    let scroller = col()
        .key(page)
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(col().padding(24.0).gap(32.0).child(content));
    let scroller = scroll_fade_y(
        look,
        scroller,
        gallery.fades,
        [FadeSize::Auto; 2],
        |g: &mut Gallery| &mut g.fades,
    );
    let scroller = scroll_area(look, page, &gallery.bar, BarLook::Overlay, scroller).grow(1.0);

    window_root(cx, look, col().child(bar).child(scroller), overlays)
}

fn show(gallery: &mut Gallery, page: usize, scheme: ColorScheme) {
    gallery.page = page;
    gallery.scheme = scheme;
}

fn main() {
    let spec = AppSpec {
        scenes: &[
            ("colours-light", |g| show(g, 0, ColorScheme::Light)),
            ("colours-dark", |g| show(g, 0, ColorScheme::Dark)),
            ("type-light", |g| show(g, 1, ColorScheme::Light)),
            ("type-dark", |g| show(g, 1, ColorScheme::Dark)),
            ("icons-light", |g| show(g, 2, ColorScheme::Light)),
            ("icons-dark", |g| show(g, 2, ColorScheme::Dark)),
            ("motion-light", |g| {
                show(g, 3, ColorScheme::Light);
                g.motion.popup = true;
            }),
            ("motion-dark", |g| show(g, 3, ColorScheme::Dark)),
            ("controls-light", |g| show(g, 4, ColorScheme::Light)),
            ("controls-dark", |g| show(g, 4, ColorScheme::Dark)),
            ("dialog-light", |g| {
                show(g, 3, ColorScheme::Light);
                g.motion.dialog = true;
            }),
            ("popups-light", |g| {
                show(g, 5, ColorScheme::Light);
            }),
            ("popups-dark", |g| {
                show(g, 5, ColorScheme::Dark);
            }),
            ("menu-light", |g| {
                show(g, 5, ColorScheme::Light);
                g.popups.menu.open();
            }),
            ("menu-dark", |g| {
                show(g, 5, ColorScheme::Dark);
                g.popups.menu.open();
            }),
            ("select-light", |g| {
                show(g, 5, ColorScheme::Light);
                g.popups.select.open();
            }),
            ("select-dark", |g| {
                show(g, 5, ColorScheme::Dark);
                g.popups.select.open();
            }),
            ("stash-light", |g| {
                show(g, 5, ColorScheme::Light);
                g.popups.stash = true;
            }),
            ("stash-dark", |g| {
                show(g, 5, ColorScheme::Dark);
                g.popups.stash = true;
            }),
            ("popover-light", |g| {
                show(g, 5, ColorScheme::Light);
                g.popups.about = true;
            }),
            ("popover-dark", |g| {
                show(g, 5, ColorScheme::Dark);
                g.popups.about = true;
            }),
            ("combobox-light", |g| {
                show(g, 5, ColorScheme::Light);
                g.popups.people.open();
            }),
            ("combobox-dark", |g| {
                show(g, 5, ColorScheme::Dark);
                g.popups.people.open();
            }),
            ("slash-light", |g| {
                show(g, 5, ColorScheme::Light);
                g.popups.slash = true;
            }),
            ("slash-dark", |g| {
                show(g, 5, ColorScheme::Dark);
                g.popups.slash = true;
            }),
            ("date-light", |g| {
                show(g, 5, ColorScheme::Light);
                if let Some(today) = g.popups.date.value() {
                    g.popups.date.open(today);
                }
            }),
            ("date-dark", |g| {
                show(g, 5, ColorScheme::Dark);
                if let Some(today) = g.popups.date.value() {
                    g.popups.date.open(today);
                }
            }),
            ("color-light", |g| {
                show(g, 5, ColorScheme::Light);
                g.popups.pick_color = true;
            }),
            ("color-dark", |g| {
                show(g, 5, ColorScheme::Dark);
                g.popups.pick_color = true;
            }),
            ("lists-light", |g| show(g, 6, ColorScheme::Light)),
            ("lists-dark", |g| show(g, 6, ColorScheme::Dark)),
            ("dialogs-light", |g| show(g, 7, ColorScheme::Light)),
            ("dialogs-dark", |g| show(g, 7, ColorScheme::Dark)),
            ("rename-light", |g| {
                show(g, 7, ColorScheme::Light);
                g.dialogs.open = true;
            }),
            ("rename-dark", |g| {
                show(g, 7, ColorScheme::Dark);
                g.dialogs.open = true;
            }),
            ("confirm-light", |g| {
                show(g, 7, ColorScheme::Light);
                g.dialogs.confirms.ask(dialogs::disconnect());
            }),
            ("confirm-dark", |g| {
                show(g, 7, ColorScheme::Dark);
                g.dialogs.confirms.ask(dialogs::disconnect());
            }),
            ("toasts-light", |g| {
                show(g, 7, ColorScheme::Light);
                g.dialogs.waiting = vec![dialogs::failed, dialogs::archived, dialogs::sending];
            }),
            ("toasts-dark", |g| {
                show(g, 7, ColorScheme::Dark);
                g.dialogs.waiting = vec![dialogs::failed, dialogs::archived, dialogs::sending];
            }),
        ],
        poll: Some(|g, _, tx| dialogs::poll(g, tx)),
        ..AppSpec::new("Kisa kit", (900.0, 670.0), Gallery::default, view)
    };
    App::new(fonts::with_fonts(spec))
        .font_smoothing(fonts::MAIN_SMOOTHING)
        .on_key_capture(|g, event, tx| event.key == Key::Function(6) && g.dialogs.toasts.focus(tx))
        .run();
}
