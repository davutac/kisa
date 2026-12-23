use crate::{Gallery, Page, section};
use kisa_kit::collapse::{collapsible_height, collapsible_width};
use kisa_kit::glide::{glide_row, glide_stack};
use kisa_kit::motion::{self, TW, secs};
use kisa_kit::paint::{hairline, radius, shadow, shadows};
use kisa_kit::popup::{dialog_backdrop, dialog_layer, dialog_panel, popup_shell};
use kisa_kit::spinner::spinner;
use kisa_kit::ui::button::{Button, Variant};
use kisa_kit::{Look, font};
use rune::{Align, El, Side, col, el, row, text};

const ROW: f32 = 36.0;

pub struct State {
    pub popup: bool,
    pub dialog: bool,
    panel: bool,
    sidebar: bool,
    rows: Vec<u8>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            popup: false,
            dialog: false,
            panel: true,
            sidebar: true,
            rows: (1..=5).collect(),
        }
    }
}

fn button(key: &'static str, label: &'static str) -> Button {
    Button::new(key).label(label).variant(Variant::Secondary)
}

fn card(look: Look, content: El) -> El {
    hairline(
        shadows(
            col()
                .padding(16.0)
                .gap(8.0)
                .radius(radius::LG)
                .fill(look.theme.popover)
                .child(content),
            shadow::MD,
        ),
        look.theme.foreground,
    )
}

fn rows(state: &State, look: Look) -> El {
    let height = f32::from(u8::try_from(state.rows.len()).unwrap_or(u8::MAX)) * ROW;
    let rows = state.rows.iter().zip(0_u8..).map(|(&id, place)| {
        let content = row()
            .items_center()
            .px(12.0)
            .border_sides([0.0, 0.0, 1.0, 0.0], look.theme.border)
            .child(text(format!("Conversation {id}, press to archive")).font(font::LIST))
            .on_press(move |g: &mut Gallery| g.motion.rows.retain(|row| *row != id));
        glide_row(
            look,
            format!("mail-{id}"),
            f32::from(place) * ROW,
            ROW,
            content,
        )
    });
    glide_stack("mail", height).children(rows)
}

fn collapsing(state: &State, look: Look) -> El {
    let sidebar = collapsible_width(
        state.sidebar,
        160.0,
        look.motion.motion_tween(secs::SIDEBAR),
        col()
            .fill(look.theme.sidebar_accent)
            .padding(12.0)
            .child(text("Sidebar").font(font::SM)),
    );
    let panel = collapsible_height(
        state.panel,
        look.motion.css_safe(secs::DEFAULT, TW),
        col()
            .padding(12.0)
            .children(["Clients", "Hiring", "Receipts"].map(|label| text(label).font(font::LIST))),
    );

    row()
        .h(160.0)
        .border(1.0, look.theme.border)
        .child(sidebar.key("sidebar"))
        .child(
            col()
                .grow(1.0)
                .padding(12.0)
                .gap(8.0)
                .items_start()
                .child(
                    row()
                        .gap(8.0)
                        .child(
                            button("side", "Sidebar")
                                .on_press(|g: &mut Gallery| g.motion.sidebar = !g.motion.sidebar)
                                .build(look),
                        )
                        .child(
                            button("labels", "Labels")
                                .on_press(|g: &mut Gallery| g.motion.panel = !g.motion.panel)
                                .build(look),
                        ),
                )
                .child(panel.key("panel"))
                .child(text("Below the panel").font(font::LIST)),
        )
}

fn overlays(state: &State, look: Look) -> Vec<El> {
    let mut overlays = Vec::new();
    if state.popup {
        let panel = card(look, text("Grows from its button").font(font::XS_RELAXED));
        overlays.push(
            popup_shell(look, Side::Bottom, Align::Start, panel)
                .key("popup")
                .anchored("open-popup", Side::Bottom, Align::Start, 4.0),
        );
    }
    let panel = card(
        look,
        col()
            .w(320.0)
            .gap(8.0)
            .child(text("Discard this draft?").font(font::medium(font::SM)))
            .child(
                text("Press Escape or outside to close.")
                    .font(font::XS_RELAXED)
                    .color(look.theme.muted_foreground),
            ),
    );
    rune_headless::Dialog::new("dialog")
        .open(state.dialog)
        .scrim(dialog_backdrop(look))
        .layer_box(dialog_layer(look))
        .content_key("dialog-panel")
        .content(dialog_panel(panel))
        .on_close(|g: &mut Gallery| g.motion.dialog = false)
        .build(&mut overlays);
    overlays
}

pub fn page(gallery: &Gallery, look: Look) -> Page {
    let state = &gallery.motion;
    let openers = row()
        .gap(8.0)
        .items_center()
        .child(
            button("open-popup", "Popup")
                .on_press(|g: &mut Gallery| g.motion.popup = !g.motion.popup)
                .build(look),
        )
        .child(
            button("open-dialog", "Dialog")
                .on_press(|g: &mut Gallery| g.motion.dialog = true)
                .build(look),
        )
        .child(spinner(look, 16.0))
        .child(motion::pulse(
            el().key("pulse")
                .size(120.0, 12.0)
                .radius(6.0)
                .fill(look.theme.muted),
            look.motion,
        ))
        .child(
            button("refill", "Bring the rows back")
                .on_press(|g: &mut Gallery| g.motion.rows = (1..=5).collect())
                .build(look),
        );

    Page {
        content: col()
            .gap(32.0)
            .child(section(look, "Popups, spinner, pulse", openers))
            .child(section(look, "Collapsing", collapsing(state, look)))
            .child(section(look, "Rows", rows(state, look))),
        overlays: overlays(state, look),
    }
}
