//! Where the mailbox page is, in the titlebar: the scope, then the mailbox, or a label and the labels
//! above it, then the subject of an open conversation.
//!
//! The scope opens its Inbox and a parent label opens that label, so the path can be climbed with
//! the sidebar hidden. Under a conversation the mailbox leads back to the list, as Escape does. Only
//! the crumbs themselves do not drag the window.

use super::accounts::provider_icon;
use super::titlebar::SLOT;
use crate::data::label_rows;
use crate::data::labels::name_order;
use crate::hotkeys::{self, Command};
use crate::nav::{self, Target};
use crate::reader;
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{AccountProvider, Mailbox, MailboxPlace};
use kisa_kit::icons::{self, lucide::HOUSE, lucide::USER_ROUND};
use kisa_kit::motion::secs;
use kisa_kit::paint::radius;
use kisa_kit::theme::pct;
use kisa_kit::{Look, font};
use rune::{Cx, El, Tx, row, text};

const WIDEST_CRUMB: f32 = 192.0;
/// Up to this width a conversation's subject takes the place of the scope's name.
const NARROW: f32 = 672.0;

pub fn breadcrumb(ui: &Ui, look: Look, cx: &mut Cx<Ui>) -> El {
    let theme = look.theme;
    let nav = &ui.main().nav;
    let place = nav.place();
    let is_reading = ui.main().reader.is_some();
    let is_label = matches!(place, MailboxPlace::Label(_));

    let items = if is_label {
        label_rows::items(&ui.data.labels, &nav::scope(ui), name_order(ui))
    } else {
        Vec::new()
    };
    let mut parts = vec![scope(ui, look, cx, is_reading)];
    for (at, crumb) in nav::crumbs(place, &items).into_iter().enumerate() {
        parts.push(slash(look));
        let key = format!("crumb-{at}");
        let part = match crumb.place {
            Some(parent) => {
                let target = Target {
                    account_id: nav.account().cloned(),
                    place: parent,
                };
                link(look, &key, crumb.name, None, move |ui, tx| {
                    nav::open(ui, target.clone(), tx);
                })
            }
            None if is_reading => {
                let title = hotkeys::title(ui, Command::ThreadClose, &back_label(place));
                link(look, &key, crumb.name, Some(title), |ui, tx| {
                    reader::close(ui, MAIN, tx);
                })
            }
            None => here(look, crumb.name, false),
        };
        parts.push(if is_label {
            part.shrink().min_w(0.0)
        } else {
            part
        });
    }
    let subject = ui
        .main()
        .reader
        .as_ref()
        .and_then(|reader| reader.subject());
    if let Some(subject) = subject {
        let subject = if subject.is_empty() {
            "(No subject)".to_owned()
        } else {
            subject.to_owned()
        };
        parts.push(slash(look));
        parts.push(here(look, subject, true).shrink());
    }

    let list = row()
        .min_w(0.0)
        .shrink()
        .items_center()
        .gap(8.0)
        .children(parts);
    // Beside the sidebar the titlebar starts where the page does, so the crumbs take the rows' inset
    // to stand over their text. Without it they follow the shell's buttons.
    let inset = if ui.prefs.sidebar_open() { 16.0 } else { 0.0 };
    row()
        .role("navigation")
        .label("breadcrumb")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .items_center()
        .pl(inset)
        .child(list.color(theme.muted_foreground))
}

fn slash(look: Look) -> El {
    text("/")
        .font(font::SM)
        .color(pct(look.theme.muted_foreground, 0.7))
        .px(2.0)
        .a11y_hidden()
}

/// The place on screen, or the conversation over it.
fn here(look: Look, name: String, is_subject: bool) -> El {
    let (style, role) = if is_subject {
        (font::semibold(font::SM), "heading")
    } else {
        (font::medium(font::SM), "text")
    };
    text(name.clone())
        .font(style)
        .color(look.theme.foreground)
        .truncate()
        .min_w(0.0)
        .role(role)
        .help_when_truncated(name)
}

/// The account whose mail is on screen, or all of them. It opens their Inbox.
fn scope(ui: &Ui, look: Look, cx: &mut Cx<Ui>, is_reading: bool) -> El {
    let theme = look.theme;
    let curve = look.motion.css_transition(secs::DEFAULT);
    let account = ui
        .main()
        .nav
        .account()
        .and_then(|account_id| ui.data.accounts.get(account_id));
    let name = account.map_or_else(
        || "All accounts".to_owned(),
        |account| account.account_id.as_str().to_owned(),
    );
    let inked = |el: El| {
        el.color(theme.muted_foreground)
            .group_color(theme.foreground)
            .group_motion(curve, curve)
    };
    let art = match account {
        Some(account) if account.provider != AccountProvider::Imap => {
            provider_icon(look, account.provider, theme.muted_foreground)
        }
        Some(_) => inked(icons::stroke(&USER_ROUND, 16.0, 2.0)),
        None => inked(icons::stroke(&HOUSE, 16.0, 2.0)),
    };
    let is_narrow = cx
        .layout_with(SLOT, |rect| rect[2] <= NARROW)
        .unwrap_or(false);
    let label = (!is_reading || !is_narrow).then(|| {
        inked(text(name.clone()).font(font::SM))
            .truncate()
            .shrink()
            .min_w(0.0)
    });
    let title = hotkeys::title(ui, Command::AppOpenInbox, &format!("{name} Inbox"));
    let face = row()
        .key("crumb-scope")
        .min_w(16.0)
        .max_w(WIDEST_CRUMB)
        .shrink()
        .items_center()
        .gap(8.0)
        .radius(radius::SM)
        .hover_group_pointer()
        .no_window_drag()
        .child(art)
        .children(label);
    rune_headless::Button::new(face)
        .label(name)
        .on_press(|ui: &mut Ui, tx: &mut Tx| nav::open_inbox(ui, tx))
        .build()
        .help(title)
}

/// A crumb that goes somewhere. `title` is its tooltip, if it does more than open what it names.
fn link(
    look: Look,
    key: &str,
    name: String,
    title: Option<String>,
    on_press: impl Fn(&mut Ui, &mut Tx) + 'static,
) -> El {
    let theme = look.theme;
    let curve = look.motion.css_transition(secs::DEFAULT);
    let words = text(name.clone())
        .font(font::SM)
        .color(theme.muted_foreground)
        .group_color(theme.foreground)
        .group_motion(curve, curve)
        .truncate()
        .shrink()
        .min_w(0.0);
    let words = match title {
        Some(_) => words,
        None => words.help_when_truncated(name.as_str()),
    };
    let face = row()
        .key(key.to_owned())
        .max_w(WIDEST_CRUMB)
        .radius(radius::SM)
        .hover_group_pointer()
        .no_window_drag()
        .child(words);
    let button = rune_headless::Button::new(face)
        .label(name)
        .on_press(on_press)
        .build();
    match title {
        Some(title) => button.help(title),
        None => button,
    }
}

/// What leaving a conversation for this place is called.
pub fn back_label(place: &MailboxPlace) -> String {
    let name = match place {
        MailboxPlace::Label(label) => label,
        MailboxPlace::System(Mailbox::Spam) => "spam",
        MailboxPlace::System(Mailbox::Sent) => "sent",
        MailboxPlace::System(Mailbox::Starred) => "starred",
        MailboxPlace::System(Mailbox::Trash) => "trash",
        MailboxPlace::System(Mailbox::Inbox) => "inbox",
    };
    format!("Back to {name}")
}
