//! Who a message is from and to, over its header. Each address copies itself.

use super::address::{self, extract_email_addresses};
use crate::ui::Ui;
use crate::windows::WindowId;
use kisa_contracts::ThreadMessage;
use kisa_kit::icons::lucide::COPY;
use kisa_kit::motion::secs;
use kisa_kit::paint::radius;
use kisa_kit::theme::pct;
use kisa_kit::ui::toast::{Toast, ToastKind};
use kisa_kit::{Look, font};
use rune::{Align, Color, Cursor, El, Tx, col, el, icon, row, text};

const AVATAR: f32 = 32.0;
/// What the labels take: From, To, Cc, Bcc.
const LABEL: f32 = 32.0;
/// Between two addresses. The space does not break the line.
const COMMA: &str = ",\u{a0}";

pub fn participants(
    ui: &Ui,
    win: WindowId,
    look: Look,
    message: &ThreadMessage,
    picture: Option<El>,
) -> El {
    let from = address::parse(&message.from);
    // Mail of the user's own goes by the name set for the account when it carries none.
    let own_name = ui
        .data
        .accounts
        .all()
        .iter()
        .find(|account| account.account_id.as_str().to_lowercase() == from.email.to_lowercase())
        .and_then(|account| account.display_name.as_deref());
    let name = from.name.or(own_name);

    let to: Vec<&str> = message
        .to
        .as_deref()
        .map(|to| extract_email_addresses(to).collect())
        .unwrap_or_default();
    let account_id = ui
        .reader(win)
        .map_or("", |reader| reader.key().account_id.as_str());
    let to = if to.is_empty() { vec![account_id] } else { to };

    let key = |row: &str| format!("{row}-{}", message.id);
    let list = |label: &str, emails: Vec<&str>| {
        line(look, label, addresses(win, look, &key(label), &emails))
    };
    let lines = col()
        .min_w(0.0)
        .shrink()
        .items_stretch()
        .child(line(
            look,
            "From",
            sender(win, look, &key("From"), name, from.email),
        ))
        .child(list("To", to))
        .children(
            message
                .cc
                .as_deref()
                .map(|cc| list("Cc", address::listed(cc))),
        )
        .children(
            message
                .bcc
                .as_deref()
                .map(|bcc| list("Bcc", address::listed(bcc))),
        );
    row()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .items_start()
        .gap(12.0)
        .child(avatar(look, name.unwrap_or(from.email), picture))
        .child(lines)
}

fn avatar(look: Look, of: &str, picture: Option<El>) -> El {
    let ink = look.theme.foreground;
    let first = of.trim().chars().next().map_or_else(
        || "?".to_owned(),
        |first| first.to_uppercase().collect::<String>(),
    );
    let tile = col()
        .size(AVATAR, AVATAR)
        .mt(4.0)
        .radius(radius::LG)
        .center()
        .a11y_hidden();
    match picture {
        Some(picture) => tile.clip_rounded(radius::LG).child(picture),
        None => tile.fill(pct(ink, 0.08)).child(
            text(first)
                .font(font::medium(font::SM))
                .color(pct(ink, 0.8)),
        ),
    }
}

fn line(look: Look, label: &str, content: El) -> El {
    row()
        .min_w(0.0)
        .items_baseline()
        .gap(8.0)
        .child(
            text(label)
                .font(font::XS)
                .color(look.theme.muted_foreground)
                .w(LABEL),
        )
        .child(content)
}

fn sender(win: WindowId, look: Look, key: &str, name: Option<&str>, email: &str) -> El {
    let theme = look.theme;
    let title = match name {
        Some(name) => format!("{name} <{email}>"),
        None => email.to_owned(),
    };
    let ink = if name.is_some() {
        theme.muted_foreground
    } else {
        theme.foreground
    };
    let style = if name.is_some() {
        font::LIST
    } else {
        font::medium(font::LIST)
    };
    let name = name.map(|name| {
        text(name)
            .font(font::semibold(font::SM))
            .color(theme.foreground)
            .truncate()
            .max_w_frac(0.55)
    });
    row()
        .shrink()
        .min_w(0.0)
        .items_baseline()
        .gap(8.0)
        .help(title)
        .children(name)
        .child(address_button(win, look, key, email, style, ink))
}

fn addresses(win: WindowId, look: Look, key: &str, emails: &[&str]) -> El {
    let ink = look.theme.muted_foreground;
    let parts = emails.iter().enumerate().flat_map(|(at, email)| {
        let comma = (at > 0).then(|| text(COMMA).font(font::LIST).color(ink).a11y_hidden());
        let key = format!("{key}-{at}");
        comma
            .into_iter()
            .chain([address_button(win, look, &key, email, font::LIST, ink)])
    });
    row()
        .shrink()
        .min_w(0.0)
        .help(emails.join(", "))
        .children(parts)
}

/// An address that copies itself. The icon fades in over its end, inside its box: beside it, it would
/// push the comma after it away.
fn address_button(
    win: WindowId,
    look: Look,
    key: &str,
    email: &str,
    style: rune::TextStyle,
    ink: Color,
) -> El {
    const FADE: f32 = 8.0;
    let theme = look.theme;
    let curve = look.motion.css_transition(secs::DEFAULT);
    let clear = Color::TRANSPARENT;
    let name = format!("Copy {email}");
    let copied = email.to_owned();
    let icon = row()
        .pin(None, Some(0.0), Some(0.0), Some(0.0))
        .items_center()
        .pl(12.0)
        .pr(4.0)
        .fill(theme.muted)
        .corners([0.0, radius::SM, radius::SM, 0.0])
        .clip_fade_linear(FADE, 0.0, 0.0, 0.0)
        .group_opacity(0.0, 1.0)
        .group_motion(curve, curve)
        .inert()
        .a11y_hidden()
        .child(icon(&COPY, 12.0).color(theme.foreground));
    let face = row()
        .key(format!("copy-{key}"))
        .shrink()
        .min_w(0.0)
        .px(4.0)
        .mx(-4.0)
        .radius(radius::SM)
        .clip_rounded(radius::SM)
        .hover_group()
        .cursor(Cursor::Copy)
        .fill(clear)
        .hover_fill(theme.muted)
        .hover_motion(curve, curve)
        .focus_ring(2.0, -2.0, theme.ring)
        .child(
            text(email)
                .font(style)
                .color(ink)
                .group_color(theme.foreground)
                .group_motion(curve, curve)
                .align(Align::Start)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
        .child(icon)
        .help(name.clone());
    rune_headless::Button::new(face)
        .label(name)
        .on_press(move |_: &mut Ui, tx: &mut Tx| copy(win, copied.clone(), tx))
        .build()
}

fn copy(win: WindowId, email: String, tx: &mut Tx) {
    tx.copy_then(email.clone(), move |ui: &mut Ui, copied, tx| match copied {
        Ok(()) => {
            let toast = Toast::new(ToastKind::Success, "Email copied").description(email);
            ui.toast(win, toast, tx);
        }
        Err(_) => ui.show_error(win, "Could not copy email", tx),
    });
}

/// The sender's logo, which the engine fetched and checked.
pub fn picture(image: &rune::Image) -> El {
    el().size(AVATAR, AVATAR).pixels(image.pixels())
}
