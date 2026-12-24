//! The screen of a Kisa without accounts.

use super::tiles::{self, Tiles};
use kisa_kit::icons::lucide::INFO;
use kisa_kit::motion::Motion;
use kisa_kit::paint::radius;
use kisa_kit::ui::button::{Button, Size};
use kisa_kit::{Look, font};
use rune::{Align, El, ImageCache, Pixels, ScrollSpec, Tx, col, el, icon, row, text};

static APP_ICON: &[u8] = include_bytes!("../../../../packaging/icon.png");

/// What the login screen keeps while it shows. Drop it when an account comes.
pub struct Login {
    tiles: Tiles,
    icon: Pixels,
}

impl Login {
    pub fn new(images: &ImageCache) -> Self {
        Self::with_tiles(images, Tiles::default())
    }

    /// With tiles of the caller's own, for pictures that can be compared.
    pub fn with_tiles(images: &ImageCache, tiles: Tiles) -> Self {
        // Large enough for its 40 points on any display.
        let icon = images.load_scaled(APP_ICON, 40.0, 3.0);
        Self {
            tiles,
            icon: icon.pixels().clone(),
        }
    }

    /// Moves the tiles on to `clock`, the time the window's poll was given.
    /// Nothing the view reads changes, so the poll need not return true for it.
    pub fn poll(&mut self, clock: f64, motion: Motion, tx: &mut Tx) {
        self.tiles.poll(clock, motion, tx);
    }
}

/// `legacy_notice`: a database from before the mail engine is on disk; say what
/// was left behind.
pub fn login<S: 'static>(
    state: &Login,
    lens: impl Fn(&mut S) -> &mut Login + Clone + 'static,
    look: Look,
    legacy_notice: bool,
    on_add_account: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let theme = look.theme;
    let (sized, placed) = (lens.clone(), lens.clone());

    let brand = row()
        .items_center()
        .justify_center()
        .gap(10.0)
        .mb(24.0)
        .child(
            el().size(40.0, 40.0)
                .radius(radius::XL)
                .pixels(&state.icon)
                .a11y_hidden(),
        )
        .child(
            text("Kisa")
                .font(font::tight(font::semibold(font::XL)))
                .color(theme.foreground)
                .role("heading"),
        );

    let header = col()
        .items_center()
        .gap(4.0)
        .mb(20.0)
        .child(
            text("Connect your mail")
                .font(font::medium(font::BASE))
                .color(theme.foreground)
                .role("heading"),
        )
        .child(
            text("Gmail, iCloud and other accounts sign in with an app password.")
                .font(font::XS_RELAXED)
                .color(theme.muted_foreground)
                .wrap()
                .align(Align::Center),
        );

    let mut section = col().no_window_drag().child(header);
    if legacy_notice {
        section = section.child(fresh_start(look));
    }
    let section = section.child(
        Button::new("login-add-account")
            .label("Add account")
            .size(Size::Lg)
            .height(40.0)
            .on_press(on_add_account)
            .build(look)
            .w_full(),
    );

    let block = col()
        .key("login-block")
        .on_layout_tx(move |s: &mut S, rect, tx: &mut Tx| placed(s).tiles.placed(rect, tx))
        .child(brand)
        .child(section)
        .children(tiles::view(
            &state.tiles,
            move |s: &mut S| &mut lens(s).tiles,
            look,
        ));

    col()
        .key("login")
        .role("main")
        .w_full()
        .h_full()
        .fill(theme.background)
        .window_drag()
        .on_layout_tx(move |s: &mut S, [_, _, width, height], tx: &mut Tx| {
            sized(s).tiles.resized((width, height), tx);
        })
        .scroll(ScrollSpec::default())
        .child(
            col()
                .w_full()
                .min_h(look.window.1)
                .items_center()
                .justify_center()
                .px(24.0)
                .py(24.0 + 32.0)
                .child(block.w_full().max_w(384.0)),
        )
}

/// A note, not an alert: it is read with the page, not announced over it.
fn fresh_start(look: Look) -> El {
    let theme = look.theme;
    row()
        .role("note")
        .w_full()
        .items_start()
        .gap(6.0)
        .mb(20.0)
        .px(12.0)
        .py(10.0)
        .radius(radius::LG)
        .border(1.0, theme.border)
        .border_layout()
        .fill(theme.card)
        .child(
            icon(&INFO, 14.0)
                .color(theme.card_foreground)
                .mt(2.0)
                .a11y_hidden(),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text("Kisa starts fresh in this version")
                        .font(font::medium(font::XS_RELAXED))
                        .color(theme.card_foreground)
                        .wrap(),
                )
                .child(
                    text("Add your accounts and set things up again.")
                        .font(font::XS_RELAXED)
                        .color(theme.muted_foreground)
                        .wrap(),
                ),
        )
}
