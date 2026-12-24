//! A row's first line: the checkbox, who wrote, and when.

use super::selection;
use crate::data::label_names::{SENT, STARRED, has};
use crate::rows::parts::SLIDE;
use crate::ui::Ui;
use kisa_contracts::{AccountId, AccountProvider, ThreadKey, ThreadSummary};
use kisa_kit::collapse::Width;
use kisa_kit::icons::{self, lucide::CHECK, lucide::SEND, lucide::STAR_FILLED, lucide::USER_ROUND};
use kisa_kit::island::{island, shown, still};
use kisa_kit::motion::{TW, secs};
use kisa_kit::theme::pct;
use kisa_kit::{Look, font};
use kisa_text::address::to_displayed_mailbox;
use rune::{Anim, Easing, El, Span, TextStyle, Tx, el, icon, rich, row, text};

const HEIGHT: f32 = 20.0;
const CHECKBOX: f32 = 16.0;
const GAP: f32 = 8.0;
const DOT: f32 = 8.0;

pub(super) struct Sender<'a> {
    pub thread: &'a ThreadSummary,
    pub key: &'a ThreadKey,
    /// Where this line is in the list.
    pub top: f32,
    /// The row for a screen reader, without what is done to it.
    pub name: &'a str,
    /// The room of the unread dot, which closes when the conversation is read.
    pub dot: &'a Width,
    pub is_checked: bool,
    pub is_revealed: bool,
    pub shows_account: bool,
    /// The system label of the mailbox on screen, whose mark every row would repeat.
    pub omitted: Option<&'a str>,
}

impl Sender<'_> {
    pub fn view(&self, ui: &Ui, look: Look) -> El {
        let theme = look.theme;
        let thread = self.thread;
        let curve = look.motion.css_safe(SLIDE, Easing::EASE_IN_OUT);
        let title = font::medium(font::LIST);
        let title = if thread.is_unread {
            font::semibold(title)
        } else {
            title
        };

        let mut who = row()
            .items_center()
            .gap(GAP)
            .shrink()
            .min_w(0.0)
            .child(self.checkbox(look, curve))
            .child(self.dot(look));
        who = who.child(names(look, &thread.from, title));
        let is_marked = |label: &str| has(&thread.labels, label) && self.omitted != Some(label);
        if is_marked(STARRED) {
            who = who.child(
                icon(&STAR_FILLED, 14.0)
                    .color(theme.mail_star)
                    .a11y_hidden(),
            );
        }
        if is_marked(SENT) {
            let mark = icons::stroke(&SEND, 12.0, 2.0);
            who = who.child(mark.color(theme.muted_foreground).a11y_hidden());
        }

        let slides = row()
            .key("who")
            .shrink()
            .min_w(0.0)
            .offset(
                if self.is_revealed {
                    0.0
                } else {
                    -(CHECKBOX + GAP)
                },
                0.0,
            )
            .offset_motion(curve);
        let date_ink = if thread.is_unread {
            theme.foreground
        } else {
            theme.muted_foreground
        };
        let date = font::tabular(font::XS);
        let date = text(ui.clock.dates().mail_date(thread.latest_at, ui.clock.now()))
            .font(if thread.is_unread {
                font::medium(date)
            } else {
                date
            })
            .color(date_ink);
        let chip = self
            .shows_account
            .then(|| account_chip(ui, look, &thread.account_id).max_w_frac(0.35));
        let room = if self.shows_account { 4.0 } else { 0.0 };
        row()
            .w_full()
            .h(HEIGHT)
            .items_center()
            .gap(GAP)
            .child(island(slides, who))
            .child(el().grow(1.0).ml(-GAP))
            .children(chip)
            .child(date.ml(room))
    }

    /// The unread dot with the gap before it. It fades as its room closes, and cannot reach the name.
    fn dot(&self, look: Look) -> El {
        let is_unread = self.thread.is_unread;
        let dot = unread_dot(look).pin(Some(GAP), Some(0.0), None, None);
        let fades = look.motion.css_transition(secs::DEFAULT);
        let place = el()
            .key("unread")
            .h(DOT)
            .ml(-GAP)
            .clip_x()
            .animated_changes()
            .child(shown(dot, is_unread, fades));
        self.dot
            .size(place, look.motion.css_safe(secs::DEFAULT, TW))
    }

    fn checkbox(&self, look: Look, curve: Anim) -> El {
        let theme = look.theme;
        let mut face = row()
            .key(format!("check-{}", super::row_key(self.key)))
            .size(CHECKBOX, CHECKBOX)
            .radius(4.0)
            .center()
            .no_window_drag();
        face = if self.is_checked {
            face.fill(theme.primary)
                .child(still(icon(&CHECK, 14.0).color(theme.primary_foreground)))
        } else {
            face.fill(pct(theme.input, theme.pick(0.5, 0.8)))
                .border(1.0, pct(theme.muted_foreground, 0.8))
        };
        let target = el()
            .key("target")
            .pin(Some(-8.0), Some(-8.0), Some(-8.0), Some(-8.0))
            .hit()
            .a11y_hidden();
        let (toggled, dragged) = (self.key.clone(), self.key.clone());
        let top = self.top + (HEIGHT - CHECKBOX) / 2.0;
        let control = rune_headless::Checkbox::new(self.is_checked, face.child(target))
            .label(format!("Select {}", self.name))
            .on_toggle_tx(move |ui: &mut Ui, tx: &mut Tx| {
                // Under the pointer the press has ticked it already.
                if tx.press_point().is_none() {
                    selection::toggle(ui, &toggled);
                }
            })
            .build()
            .tab_index(-1)
            .on_drag(move |ui: &mut Ui, event, tx| {
                let y = top + event.y;
                selection::drag(ui, &dragged, y, true, event, tx);
            });
        shown(
            el().key("check").child(still(control)),
            self.is_revealed,
            curve,
        )
    }
}

/// Name and address in two looks, but one text, so that it ends in one ellipsis.
fn names(look: Look, from: &str, font: TextStyle) -> El {
    let theme = look.theme;
    let sender = to_displayed_mailbox(from);
    let words = match sender.name {
        None => text(sender.address),
        Some(name) => {
            let start = name.len();
            let line = format!("{name}  {}", sender.address);
            let quiet = Span::new(start, line.len())
                .size(12.0)
                .weight(400.0)
                .color(theme.muted_foreground);
            rich(line, vec![quiet])
        }
    };
    words
        .font(font)
        .color(theme.foreground)
        .truncate()
        .shrink()
        .min_w(0.0)
}

/// How wide the place of a row's unread dot is now.
pub(super) fn dot_room(thread: &ThreadSummary) -> f32 {
    if thread.is_unread { GAP + DOT } else { 0.0 }
}

pub(crate) fn unread_dot(look: Look) -> El {
    el().size(DOT, DOT)
        .radius(DOT / 2.0)
        .fill(look.theme.unread)
        .a11y_hidden()
}

pub(super) fn provider(ui: &Ui, account_id: &AccountId) -> AccountProvider {
    let account = ui.data.accounts.get(account_id);
    account.map_or(AccountProvider::Imap, |account| account.provider)
}

/// Which account a conversation belongs to, where a list mixes accounts. One that is no longer
/// connected keeps the icon of a person.
pub(crate) fn account_chip(ui: &Ui, look: Look, account_id: &AccountId) -> El {
    let theme = look.theme;
    let art = match provider(ui, account_id) {
        AccountProvider::Gmail => icons::gmail(12.0),
        AccountProvider::Icloud => icons::icloud(look, 12.0),
        AccountProvider::Outlook => icons::outlook(12.0),
        AccountProvider::Imap => {
            icons::stroke(&USER_ROUND, 12.0, 2.0).color(theme.muted_foreground)
        }
    };
    row()
        .shrink()
        .min_w(0.0)
        .items_center()
        .gap(4.0)
        .child(art)
        .child(
            text(account_id.as_str().to_owned())
                .font(font::sized(11.0, font::leading::RELAXED))
                .color(theme.muted_foreground)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
}
