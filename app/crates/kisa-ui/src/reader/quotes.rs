//! The earlier messages a reply carries along, folded into a line of buttons under it. One of them can
//! be open.

use super::address;
use super::bodies::{self, BodyId, Part};
use super::body_view::body;
use super::conversation::FOLD;
use super::message;
use crate::ui::Ui;
use crate::windows::WindowId;
use kisa_contracts::ThreadMessage;
use kisa_html::QuotedMessage;
use kisa_kit::icons::lucide::{ARROW_UP, TEXT_QUOTE};
use kisa_kit::island::shown;
use kisa_kit::motion::{TW, secs};
use kisa_kit::paint::{corners_over, radius};
use kisa_kit::scroll_fade::{FadeSize, scroll_fade_x};
use kisa_kit::theme::pct;
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::toggle::{Toggle, toggle_group};
use kisa_kit::ui::toolbar::toolbar;
use kisa_kit::{Look, font};
use rune::{Color, El, Tx, col, el, icon, row, text};

const EDGE: Option<f32> = Some(0.0);

pub fn quotes(ui: &Ui, win: WindowId, look: Look, message: &ThreadMessage) -> Option<El> {
    let reader = ui.reader(win)?;
    let parts = reader.bodies.parts(&message.id)?;
    let quotes = parts.quotes();
    if quotes.is_empty() {
        return None;
    }
    let matched = |at: usize| {
        let id = parts.matches.get(at)?.as_ref()?;
        let messages = &reader.thread.as_ref()?.messages;
        messages.iter().find(|message| message.id == *id)
    };
    let open = reader.bodies.open_quote(&message.id);
    let chips = quotes.iter().enumerate().map(|(at, quote)| {
        chip(
            ui,
            win,
            look,
            message,
            at,
            quote,
            matched(at),
            open == Some(at),
        )
    });
    let mut line = vec![
        icon(&TEXT_QUOTE, 14.0).color(look.theme.muted_foreground),
        toggle_group("Quoted message").gap(4.0).children(chips),
    ];
    if let Some(shown) = open.and_then(matched) {
        let id = shown.id.clone();
        let show = Button::new(format!("show-quoted-{}", message.id))
            .variant(Variant::Ghost)
            .size(Size::Sm)
            .icon(&ARROW_UP)
            .label("Show in conversation")
            .px(8.0)
            .on_press(move |ui: &mut Ui, tx: &mut Tx| message::go_to(ui, win, &id, tx))
            .build(look);
        line.push(row().grow(1.0).justify_end().child(show));
    }
    let key = format!("quotes-{}", message.id);
    let fades = reader
        .quote_fades
        .get(&message.id)
        .copied()
        .unwrap_or_default();
    let of = message.id.clone();
    let scroller = toolbar("Quoted messages", line)
        .key(key)
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(6.0)
        .scroll_x();
    let scroller = scroll_fade_x(
        look,
        scroller,
        fades,
        [FadeSize::Auto; 2],
        move |ui: &mut Ui| {
            ui.reader_mut(win)
                .quote_fades
                .entry(of.clone())
                .or_default()
        },
    );
    // Each has a place of its own, so that one slides shut while another slides open.
    let slide = look.motion.css_safe(FOLD.as_secs_f32(), TW);
    let panels = quotes.iter().enumerate().map(|(at, quote)| {
        let id = BodyId::new(&message.id, Part::Quote(at));
        let panel = reader.bodies.is_unfolded(&id).then(|| {
            let panel = panel(ui, win, look, message, at, quote, matched(at));
            col().w_full().items_stretch().pt(8.0).child(panel)
        });
        message::fold(format!("quote-fold-{at}"), open == Some(at), slide, panel)
    });
    Some(
        col()
            .key("quotes")
            .w_full()
            .min_w(0.0)
            .items_stretch()
            .px(16.0)
            .pt(4.0)
            .pb(16.0)
            .child(scroller)
            .children(panels),
    )
}

/// Whom a quote is from. What the conversation itself says goes before what the quote claims.
fn label<'a>(quote: &'a QuotedMessage, matched: Option<&'a ThreadMessage>) -> &'a str {
    match matched {
        Some(message) => address::parse(&message.from).label(),
        None => {
            let sender = &quote.sender;
            let known = sender.name.as_deref().or(sender.email.as_deref());
            known.unwrap_or("Earlier message")
        }
    }
}

#[expect(clippy::too_many_arguments, reason = "one quote and where it stands")]
fn chip(
    ui: &Ui,
    win: WindowId,
    look: Look,
    message: &ThreadMessage,
    at: usize,
    quote: &QuotedMessage,
    matched: Option<&ThreadMessage>,
    is_open: bool,
) -> El {
    let name = label(quote, matched).to_owned();
    let dates = ui.clock.dates();
    let date = matched.map(|message| dates.mail_date(message.sent_at, ui.clock.now()));
    // The date is spoken in full.
    let spoken = match matched {
        Some(message) => format!("{name} {}", dates.exact(message.sent_at)),
        None => name.clone(),
    };
    let id = message.id.clone();
    Toggle::new(format!("quote-{}-{at}", message.id), spoken, is_open)
        .variant(Variant::Outline)
        .size(Size::Sm)
        .face(move |face| {
            let words = |ink| words(&name, date.as_deref(), ink);
            let curve = look.motion.css_transition(secs::DEFAULT);
            // Two layers that fade into each other, in step with the fill under them.
            let pressed = words(look.theme.primary_foreground)
                .pin(EDGE, EDGE, EDGE, EDGE)
                .a11y_hidden()
                .inert();
            face.child(
                row()
                    .min_w(0.0)
                    .shrink()
                    .child(shown(words(look.theme.foreground), !is_open, curve))
                    .child(shown(pressed, is_open, curve)),
            )
        })
        .on_toggle(move |ui: &mut Ui, tx: &mut Tx| bodies::toggle_quote(ui, win, &id, at, tx))
        .build(look)
        .max_w(224.0)
}

/// What a chip says, in one colour.
fn words(name: &str, date: Option<&str>, ink: Color) -> El {
    row()
        .items_center()
        .gap(4.0)
        .min_w(0.0)
        .shrink()
        .child(
            text(name)
                .font(font::medium(font::XS_RELAXED))
                .color(ink)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
        .children(date.map(|date| {
            text(date)
                .font(font::tabular(font::medium(font::XS_RELAXED)))
                .color(ink)
                .opacity(0.7)
        }))
}

fn panel(
    ui: &Ui,
    win: WindowId,
    look: Look,
    message: &ThreadMessage,
    at: usize,
    quote: &QuotedMessage,
    matched: Option<&ThreadMessage>,
) -> El {
    let theme = look.theme;
    let id = BodyId::new(&message.id, Part::Quote(at));
    // The quote's own header line, kept as the panel's: the message under it is shown as it was
    // written, not as a quote.
    let attribution = quote.sender.attribution.as_deref().map(|line| {
        col()
            .w_full()
            .items_stretch()
            .child(
                text(line)
                    .font(font::XS)
                    .color(theme.muted_foreground)
                    .fill(pct(theme.muted, 0.4))
                    .px(16.0)
                    .py(8.0)
                    .wrap()
                    .selectable(true)
                    .w_full(),
            )
            .child(el().w_full().h(1.0).fill(theme.border))
    });
    col()
        .key(format!("quote-panel-{}-{at}", message.id))
        .w_full()
        .items_stretch()
        .role("region")
        .label(format!("Quoted message from {}", label(quote, matched)))
        .child(
            col()
                .items_stretch()
                .mx(1.0)
                .my(1.0)
                .clip_x()
                .clip_y()
                .children(attribution)
                .child(body(ui, win, look, message, &id, false))
                .child(corners_over([radius::MD - 1.0; 4], theme.card)),
        )
        // Over the corners, which would hide it.
        .child(
            el().pin(EDGE, EDGE, EDGE, EDGE)
                .radius(radius::MD)
                .border(1.0, theme.border)
                .occludes(false)
                .inert(),
        )
}
