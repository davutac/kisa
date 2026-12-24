//! A message body as it stands in the conversation: the web view, or its text, with what can be done
//! about it in the corner.

use super::bodies::{self, Body, BodyId, Part};
use super::icon_button::{IconButton, icon_button};
use super::skeleton;
use crate::hotkeys::{self, Command};
use crate::ui::Ui;
use crate::windows::WindowId;
use kisa_contracts::ThreadMessage;
use kisa_html::{BodyContent, TEXT_MESSAGE_LAYOUT};
use kisa_kit::icons::lucide::{COPY, MOON, SUN};
use kisa_kit::island::still;
use kisa_kit::motion::TW;
use kisa_kit::theme::pct;
use kisa_kit::{Look, font};
use kisa_webview::MIN_HEIGHT;
use rune::{Anim, Color, El, Icon, Live, Transition, Tx, col, el, text};

/// How far outside the visible part of the page a message is still drawn. WebKit is what makes
/// scrolling dear, and it need not follow a message nobody sees.
const NEAR: f32 = 180.0;

/// The body of a message, or of one it quotes. `takes_keys` says whether the message shortcuts are
/// about this one.
pub fn body(
    ui: &Ui,
    win: WindowId,
    look: Look,
    message: &ThreadMessage,
    id: &BodyId,
    takes_keys: bool,
) -> El {
    let Some(reader) = ui.reader(win) else {
        return el();
    };
    let bodies = &reader.bodies;
    let shown = bodies.body(id);
    let is_loading = bodies.is_loading(id);
    let near = bodies.is_near(id);
    let is_opening = reader.conversation.is_opening(&message.id) || bodies.is_opening(id);
    let (place, is_moving) = bodies.place(id, room(ui, win, id), is_opening);
    let waits_in = place.get();
    let content = match bodies.parts(&message.id) {
        // Read beside the thread that draws. It takes a moment only for the longest.
        None => web_place(win, look, id, (place, is_moving), None),
        Some(parts) if parts.is_html(id.part) && !bodies.has_failed(id) => {
            let page = shown
                .filter(|_| near)
                .map(|body| page(look, body, bodies.height(id), ui.prefs.zoom()));
            web_place(win, look, id, (place, is_moving), page)
        }
        Some(_) => {
            let fallback = match id.part {
                Part::Own | Part::Forwarded => &*message.snippet,
                Part::Quote(_) => "",
            };
            let content = BodyContent::of_message(None, bodies.text(id), fallback);
            let content = match content {
                BodyContent::Text(words) | BodyContent::Html(words) => plain(look, &words),
            };
            if bodies.lacks_web_view(id) {
                col().w_full().children([content, lacks_web_view(look)])
            } else {
                content
            }
        }
    };
    let corner = corner(ui, win, look, id, shown, takes_keys);
    // Over the message and its buttons, and gone when they can be seen. The place of a message nobody
    // sees stays empty: a skeleton breathes, which is work for every frame.
    let cover = (is_loading && bodies.may_be_near(id)).then(|| {
        // As high as the message will be, since its place grows while this fades. The rest is cut off.
        let height = waits_in.max(bodies.height(id));
        let lines = skeleton::body(look, height).fill(look.theme.card);
        skeleton::cover(look, "loading", lines).h(height)
    });
    col()
        .key(id.key())
        .w_full()
        .items_stretch()
        .fill(look.theme.card)
        .clip_y()
        .child(content)
        .children(corner)
        .children(cover)
}

/// How much room a message is given before its height is known. The last one gets what is left of the
/// window, so that what follows it does not come into view only to be pushed out again.
fn room(ui: &Ui, win: WindowId, id: &BodyId) -> f32 {
    let Some(reader) = ui.reader(win) else {
        return MIN_HEIGHT;
    };
    let messages = reader.thread.as_ref().map_or(&[][..], |t| &t.messages);
    if id.part != Part::Own || messages.last().is_none_or(|last| last.id != id.message) {
        return MIN_HEIGHT;
    }
    skeleton::room(win, messages.len())
}

/// What the web view shows, as high as the message is.
fn page(look: Look, body: &Body, height: f32, zoom: f32) -> El {
    // Its picture, under a dialog that blurs what is behind it.
    if let Some(picture) = &body.picture {
        let [left, top, ..] = picture.rect();
        return el()
            .w_full()
            .h(height)
            .child(picture.element().absolute(left, top));
    }
    body.view().set_zoom(zoom);
    body.view().set_backdrop(look.theme.card);
    body.view().element(height)
}

/// The place of a web view. It is as high as the message whether or not the view is in it, so that
/// nothing moves as views come and go.
fn web_place(
    win: WindowId,
    look: Look,
    id: &BodyId,
    (height, is_moving): (Live<f32>, bool),
    page: Option<El>,
) -> El {
    let curve = if is_moving {
        look.motion.css_safe(bodies::REVEAL, TW)
    } else {
        Anim::INSTANT
    };
    let window = rune::memo::window_height().unwrap_or(0.0);
    let id = id.clone();
    col()
        .w_full()
        // Only its height moves. Rune would fade it in too, and hides a web view in what fades.
        .animated_changes()
        .transition(Transition::none())
        .live_height(height.smooth_with(curve))
        .clip_y()
        .items_stretch()
        .role("group")
        .label("Email message content")
        .on_layout_tx(move |ui: &mut Ui, [_, top, _, height], tx| {
            let is_near = ui.reader(win).is_some_and(|reader| {
                // The page is laid out after what is in it, so the first time the window stands in.
                let (from, visible) = match reader.viewport {
                    [_, from, _, visible] if visible > 0.0 => (from, visible),
                    _ => (0.0, window),
                };
                top < from + visible + NEAR && top + height > from - NEAR
            });
            if !bodies::near_changed(ui, win, &id, is_near, tx) {
                tx.live_only();
            }
        })
        .children(page.map(still))
}

/// Text as the sender wrote it, line breaks and all. Nothing in it is markup.
fn plain(look: Look, words: &str) -> El {
    let layout = TEXT_MESSAGE_LAYOUT;
    text(words)
        .font(font::px(layout.font_size, layout.line_height))
        .color(look.theme.foreground)
        .wrap()
        .wrap_anywhere()
        .selectable(true)
        .w_full()
        .min_h(MIN_HEIGHT)
        .padding(16.0)
        .pr(48.0)
}

/// Why the message looks plain, and what would help.
fn lacks_web_view(look: Look) -> El {
    text(format!(
        "Shown as plain text. Install {} and restart Kisa to see this message as it was sent.",
        kisa_webview::WEB_VIEW
    ))
    .font(font::px(12.0, 18.0))
    .color(look.theme.muted_foreground)
    .wrap()
    .w_full()
    .padding(16.0)
    .pt(0.0)
}

/// Copy, and the choice of colours under it.
fn corner(
    ui: &Ui,
    win: WindowId,
    look: Look,
    id: &BodyId,
    shown: Option<&Body>,
    takes_keys: bool,
) -> Vec<El> {
    // A message on a page of its own is light in the dark theme too.
    let is_light = shown.is_some_and(Body::is_light);
    let button = |what: &str, name: &'static str, art: &'static Icon, top: f32, command| {
        let theme = look.theme;
        let (ink, hover_ink, hover_fill) = if is_light {
            (Color::BLACK, Color::BLACK, Color::BLACK.alpha(0.1))
        } else {
            (
                theme.muted_foreground,
                theme.foreground,
                pct(theme.muted, theme.pick(1.0, 0.5)),
            )
        };
        let words = if takes_keys {
            hotkeys::title(ui, command, name)
        } else {
            name.to_owned()
        };
        let id = id.clone();
        let button = IconButton {
            key: format!("{what}-{}", id.key()),
            name: name.to_owned(),
            art,
            side: 24.0,
            icon: 12.0,
            ink,
            hover_ink,
            hover_fill,
        };
        let press = move |ui: &mut Ui, tx: &mut Tx| {
            if command == Command::ThreadCopyMessage {
                bodies::copy(ui, win, &id, tx);
            } else {
                bodies::toggle_colors(ui, win, &id, tx);
            }
        };
        icon_button(look, button, press)
            .help(words)
            .pin(None, Some(top), Some(8.0), None)
    };
    let mut corner = vec![button(
        "copy",
        "Copy message body",
        &COPY,
        8.0,
        Command::ThreadCopyMessage,
    )];
    if shown.is_some_and(Body::can_choose_colors) {
        let shows_own = ui
            .reader(win)
            .is_some_and(|reader| reader.bodies.shows_own_colors(id));
        let (name, art) = if shows_own {
            ("Adapt colors to dark mode", &MOON)
        } else {
            ("Show original colors", &SUN)
        };
        let command = Command::ThreadToggleMessageColors;
        corner.push(button("colors", name, art, 36.0, command));
    }
    corner
}
