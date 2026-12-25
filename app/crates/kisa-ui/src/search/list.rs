//! What the bar lists: completions, conversations, and the way out of a search.
//!
//! While a filter is being typed its completions lead, so that Enter adds it. Otherwise the
//! conversations lead with "Show all results", so that Enter fills the mailbox's list however far the
//! matches have loaded.

use super::asking::{self, Shown};
use super::bar::{Bar, act, can_search};
use super::completions::{Completes, Completion, Completions};
use super::query::{Query, describe_scope};
use super::words::{self, Offer};
use super::{not_indexed, shows_results};
use crate::hotkeys::{self, Command};
use crate::mailbox::{self, account_chip, unread_dot};
use crate::nav;
use crate::ui::Ui;
use kisa_contracts::{SearchField, ThreadKey, ThreadSummary};
use kisa_kit::icons::{
    self,
    lucide::{
        CALENDAR_DAYS, MAIL, MAIL_OPEN, MAIL_SEARCH, PAPERCLIP, SEARCH, SEND, SPARKLES, TAG, TYPE,
        UNDO_2, USER_ROUND, X,
    },
};
use kisa_kit::island::still;
use kisa_kit::paint::radius;
use kisa_kit::scroll_fade::{FadeSize, scroll_fade_y};
use kisa_kit::spinner::spinner;
use kisa_kit::theme::pct;
use kisa_kit::ui::kbd::kbd;
use kisa_kit::{Look, font};
use kisa_text::address::to_displayed_mailbox;
use rune::{El, Icon, ScrollSpec, Tx, col, el, row, text};
use std::rc::Rc;

pub(super) const LIST: &str = "search-list";
const SHOW_ALL: &str = "show-all";
const WORDS: &str = "words";
const ASK: &str = "ask";
const LEAVE: &str = "leave-question";
const CLEAR: &str = "clear";
/// As high as it gets, and the share of the window it may take.
const HIGHEST: f32 = 448.0;
const SHARE: f32 = 0.55;

pub(super) enum Section {
    Completions(Completions),
    Conversations {
        words: Option<Offer>,
        ask: Option<asking::Offer>,
        threads: Vec<Rc<ThreadSummary>>,
    },
    /// A question in place of everything else.
    Question(Shown),
    Clear,
}

/// What a row does.
#[derive(Clone)]
pub(super) enum Action {
    Complete(Completes),
    ShowAll,
    ReadWords,
    RestoreWords,
    Ask,
    LeaveQuestion,
    Open(ThreadKey),
    Clear,
}

/// A row as the keyboard knows it.
pub(super) struct Item {
    pub id: String,
    pub action: Action,
}

pub(super) fn row_key(id: &str) -> String {
    format!("{LIST}-{id}")
}

pub(super) fn sections(ui: &Ui, bar: &Bar, query: &Query) -> Vec<Section> {
    if let Some(shown) = asking::shown(&bar.asking) {
        return vec![Section::Question(shown)];
    }
    let mut sections = vec![Section::Completions(bar.completions(ui, query))];
    if can_search(&query.live()) {
        let threads = mailbox::shown(&ui.data.pending, bar.found.threads()).collect();
        let at = usize::from(query.draft().is_some());
        let words = words::offer(ui, query);
        let ask = asking::offer(ui);
        sections.insert(
            at,
            Section::Conversations {
                words,
                ask,
                threads,
            },
        );
    }
    if shows_results(ui) {
        sections.push(Section::Clear);
    }
    sections
}

/// Every row, in the order the arrows reach them.
pub(super) fn items(sections: &[Section]) -> Vec<Item> {
    let item = |id: &str, action| Item {
        id: id.to_owned(),
        action,
    };
    let mut items = Vec::new();
    for section in sections {
        match section {
            Section::Completions(completions) => {
                for completion in &completions.items {
                    let does = Action::Complete(completion.does.clone());
                    items.push(item(&completion.id, does));
                }
            }
            Section::Conversations {
                words,
                ask,
                threads,
            } => {
                items.push(item(SHOW_ALL, Action::ShowAll));
                items.extend(words.as_ref().map(|offer| item(WORDS, does(offer))));
                items.extend(ask.as_ref().map(|_| item(ASK, Action::Ask)));
                for thread in threads {
                    let key = thread.key();
                    items.push(item(&mailbox::row_key(&key), Action::Open(key)));
                }
            }
            Section::Question(shown) => {
                if let Shown::Answered(answered) = shown {
                    for source in answered.sources() {
                        let key = source.key();
                        items.push(item(&mailbox::row_key(&key), Action::Open(key)));
                    }
                }
                items.push(item(LEAVE, Action::LeaveQuestion));
            }
            Section::Clear => items.push(item(CLEAR, Action::Clear)),
        }
    }
    items
}

fn does(offer: &Offer) -> Action {
    match offer {
        Offer::Read | Offer::Reading | Offer::ReadAgain { .. } => Action::ReadWords,
        Offer::Restore { .. } => Action::RestoreWords,
    }
}

/// The lit row: the one that was, while it is listed, else the first.
pub(super) fn lit<'a>(items: &'a [Item], last: Option<&str>) -> Option<&'a str> {
    items
        .iter()
        .find(|item| Some(item.id.as_str()) == last)
        .or(items.first())
        .map(|item| item.id.as_str())
}

// ---------------------------------------------------------------- Drawing

pub(super) fn view(
    ui: &Ui,
    look: Look,
    bar: &Bar,
    query: &Query,
    sections: &[Section],
    lit: Option<&str>,
) -> El {
    let rows = Rows { ui, look, lit };
    let groups = sections.iter().filter_map(|section| match section {
        Section::Completions(completions) if completions.items.is_empty() => None,
        Section::Completions(completions) => {
            let items = completions.items.iter().map(|item| rows.completion(item));
            Some(group(look, completions.heading, items.collect()))
        }
        Section::Conversations {
            words,
            ask,
            threads,
        } => Some(group(
            look,
            "Conversations",
            rows.conversations(bar, query, (words.as_ref(), ask.as_ref()), threads),
        )),
        Section::Question(shown) => Some(rows.question(shown)),
        Section::Clear => {
            let label = "Clear search results";
            let words = said(look, label).color(look.theme.foreground);
            let row = rows
                .row(CLEAR, label, Action::Clear)
                .child(rows.icon(&X, rows.is_lit(CLEAR)))
                .child(words);
            Some(group(look, "Results in the mailbox", vec![row]))
        }
    });
    let list = col()
        .key(LIST)
        .role("listbox")
        .label("Suggestions")
        .items_stretch()
        .shrink()
        .min_h(0.0)
        .max_h((look.window.1 * SHARE).min(HIGHEST))
        .px(4.0)
        .pb(6.0)
        .scroll(ScrollSpec::default())
        .scroll_margin(4.0)
        .preserve_focus_on_press(true)
        .children(groups);
    still(scroll_fade_y(
        look,
        list,
        bar.fades,
        [FadeSize::Auto; 2],
        |ui: &mut Ui| &mut ui.main_mut().search.bar.fades,
    ))
}

/// What a filter without completions says, over the list: a list holds only what can be chosen.
pub(super) fn hint(look: Look, sections: &[Section]) -> Option<El> {
    let completions = sections.iter().find_map(|section| match section {
        Section::Completions(completions) => Some(completions),
        _ => None,
    })?;
    if !completions.items.is_empty() {
        return None;
    }
    let words = said(look, completions.empty?);
    Some(
        col()
            .px(4.0)
            .items_stretch()
            .child(heading(look, completions.heading))
            .child(row().px(12.0).py(10.0).child(words)),
    )
}

fn group(look: Look, name: &str, rows: Vec<El>) -> El {
    col()
        .key(format!("group-{name}"))
        .role("group")
        .label(name.to_owned())
        .items_stretch()
        .child(heading(look, name).a11y_hidden())
        .children(rows)
}

fn heading(look: Look, name: &str) -> El {
    row().px(12.0).pt(12.0).pb(6.0).child(
        text(name.to_owned())
            .font(font::XS)
            .color(look.theme.muted_foreground),
    )
}

/// Muted, at the list's size, and as short as it has to be.
fn said(look: Look, words: &str) -> El {
    text(words.to_owned())
        .font(font::SM)
        .color(look.theme.muted_foreground)
        .truncate()
        .shrink()
        .min_w(0.0)
}

/// Why a model could not do what the row above offers.
fn failure(look: Look, error: &str) -> El {
    row()
        .px(12.0)
        .pb(8.0)
        .pl(40.0)
        .role("alert")
        .child(said(look, error))
}

fn icon_of(field: SearchField) -> &'static Icon {
    match field {
        SearchField::After | SearchField::Before => &CALENDAR_DAYS,
        SearchField::From => &USER_ROUND,
        SearchField::Has => &PAPERCLIP,
        SearchField::Is => &MAIL_OPEN,
        SearchField::Label => &TAG,
        SearchField::Subject => &TYPE,
        SearchField::To => &SEND,
    }
}

struct Rows<'a> {
    ui: &'a Ui,
    look: Look,
    lit: Option<&'a str>,
}

impl Rows<'_> {
    fn is_lit(&self, id: &str) -> bool {
        self.lit == Some(id)
    }

    fn icon(&self, art: &'static Icon, is_lit: bool) -> El {
        let theme = self.look.theme;
        icons::stroke(art, 16.0, 2.0).color(if is_lit {
            theme.foreground
        } else {
            theme.muted_foreground
        })
    }

    /// The row around its content. It follows the pointer as well as the keys.
    fn row(&self, id: &str, label: &str, action: Action) -> El {
        let theme = self.look.theme;
        let is_lit = self.is_lit(id);
        let over = id.to_owned();
        let row = row()
            .key(row_key(id))
            .role("option")
            .label(label.to_owned())
            .checked(is_lit)
            .focusable(false)
            .w_full()
            .min_h(36.0)
            .px(12.0)
            .py(8.0)
            .gap(12.0)
            .items_center()
            .radius(radius::LG)
            .on_pointer_move_local(move |ui: &mut Ui, _, tx: &mut Tx| {
                let lit = &mut ui.main_mut().search.bar.lit;
                if lit.as_deref() == Some(over.as_str()) {
                    tx.live_only();
                } else {
                    *lit = Some(over.clone());
                }
            })
            .on_press(move |ui: &mut Ui, tx: &mut Tx| act(ui, action.clone(), tx));
        if is_lit {
            row.fill(pct(theme.foreground, 0.1))
        } else {
            row
        }
    }

    fn completion(&self, item: &Completion) -> El {
        let theme = self.look.theme;
        let parts = [
            Some(item.label.as_str()),
            item.detail.as_deref(),
            item.count.as_deref(),
        ];
        let spoken: Vec<&str> = parts.into_iter().flatten().collect();
        // The label is what gets chosen, so the detail gives way first. A long name stops where the
        // address still shows.
        let label = said(self.look, &item.label).color(theme.foreground);
        let mut words = row().grow(1.0).min_w(0.0).gap(12.0).items_center();
        words = match &item.detail {
            None => words.child(label),
            Some(detail) => words
                .child(label.shrink_by(0.0).max_w_frac(0.6))
                .child(el().grow(1.0).ml(-12.0))
                .child(said(self.look, detail)),
        };
        let count = item.count.as_ref().map(|count| {
            text(count.clone())
                .font(font::tabular(font::XS))
                .color(theme.muted_foreground)
        });
        let action = Action::Complete(item.does.clone());
        self.row(&item.id, &spoken.join(" "), action)
            .child(self.icon(icon_of(item.field), self.is_lit(&item.id)))
            .child(words)
            .children(count)
    }

    /// Under "Show all results", so that Enter alone never asks a model.
    fn words(&self, offer: &Offer) -> Vec<El> {
        let look = self.look;
        let label = Command::SearchReadWords.label();
        let art = self.icon(&SPARKLES, self.is_lit(WORDS));
        let row = |art: El, label: &str, detail: Option<El>| {
            self.row(WORDS, label, does(offer))
                .child(art)
                .child(said(look, label).color(look.theme.foreground))
                .child(el().grow(1.0).ml(-12.0))
                .children(detail)
        };
        let key = || self.key(Command::SearchReadWords);
        match offer {
            Offer::Read => vec![row(art, label, key())],
            Offer::Reading => vec![row(spinner(look, 16.0), "Reading your words…", None)],
            Offer::ReadAgain { error } => vec![row(art, label, key()), failure(look, error)],
            Offer::Restore { typed } => {
                let art = self.icon(&UNDO_2, self.is_lit(WORDS));
                let words = said(look, typed);
                vec![row(art, "Back to your words", Some(words))]
            }
        }
    }

    fn key(&self, command: Command) -> Option<El> {
        let key = hotkeys::hint(self.ui, command);
        key.into_iter().next().map(|key| kbd(self.look, key))
    }

    fn ask(&self, offer: &asking::Offer) -> Vec<El> {
        let look = self.look;
        let label = Command::SearchAskMailbox.label();
        let row = self
            .row(ASK, label, Action::Ask)
            .child(self.icon(&MAIL_SEARCH, self.is_lit(ASK)))
            .child(said(look, label).color(look.theme.foreground))
            .child(el().grow(1.0).ml(-12.0))
            .children(self.key(Command::SearchAskMailbox));
        match offer {
            asking::Offer::Ask => vec![row],
            asking::Offer::AskAgain { error } => vec![row, failure(look, error)],
        }
    }

    /// What the answer rests on, and the way back to the search.
    fn question(&self, shown: &Shown) -> El {
        let look = self.look;
        let (art, label, sources) = match shown {
            Shown::Asked => (&X, "Stop", &[][..]),
            Shown::Answered(answered) => (&UNDO_2, "Back to search", answered.sources()),
        };
        let leave = self
            .row(LEAVE, label, Action::LeaveQuestion)
            .child(self.icon(art, self.is_lit(LEAVE)))
            .child(said(look, label).color(look.theme.foreground));
        let sources: Vec<El> = sources
            .iter()
            .map(|thread| self.conversation(thread))
            .collect();
        col()
            .items_stretch()
            .children((!sources.is_empty()).then(|| group(look, "Based on", sources)))
            .child(leave)
    }

    fn conversations(
        &self,
        bar: &Bar,
        query: &Query,
        (words, ask): (Option<&Offer>, Option<&asking::Offer>),
        threads: &[Rc<ThreadSummary>],
    ) -> Vec<El> {
        let (ui, look) = (self.ui, self.look);
        let live = query.live().format();
        let label = "Show all results";
        let mut rows = vec![
            self.row(SHOW_ALL, &format!("{label} {live}"), Action::ShowAll)
                .child(self.icon(&SEARCH, self.is_lit(SHOW_ALL)))
                .child(text(label).font(font::SM).color(look.theme.foreground))
                .child(el().grow(1.0).ml(-12.0))
                .child(said(look, &live)),
        ];
        rows.extend(words.into_iter().flat_map(|offer| self.words(offer)));
        rows.extend(ask.into_iter().flat_map(|offer| self.ask(offer)));
        rows.extend(threads.iter().map(|thread| self.conversation(thread)));
        if threads.is_empty() {
            let words = if bar.found.is_loading() {
                "Searching…".to_owned()
            } else {
                let scope = describe_scope(ui.main().nav.place(), ui.prefs.unread_only());
                let missing = not_indexed(ui, &query.live());
                let missing = missing.map_or_else(String::new, |missing| format!(" {missing}"));
                format!("Nothing matches in {scope}.{missing}")
            };
            rows.push(row().px(12.0).py(10.0).child(said(look, &words)));
        }
        rows
    }

    fn conversation(&self, thread: &ThreadSummary) -> El {
        let (ui, look) = (self.ui, self.look);
        let theme = look.theme;
        let key = thread.key();
        let id = mailbox::row_key(&key);
        let from = to_displayed_mailbox(&thread.from);
        let from = from.name.unwrap_or(from.address);
        let date = ui.clock.dates().mail_date(thread.latest_at, ui.clock.now());
        let (weight, ink) = if thread.is_unread {
            (font::semibold(font::SM), theme.foreground)
        } else {
            (font::SM, theme.muted_foreground)
        };
        let shows_account = nav::scope(ui).len() > 1;
        let account = if shows_account {
            format!(" {}", thread.account_id)
        } else {
            String::new()
        };
        let spoken = format!("{from} {}{account} {date}", thread.subject);
        let who = row()
            .items_center()
            .gap(8.0)
            .min_w(0.0)
            .children(thread.is_unread.then(|| unread_dot(look)))
            .child(said(look, &from).font(weight).color(theme.foreground));
        let subject = text(thread.subject.clone())
            .font(font::sized(12.0, 20.0 / 12.0))
            .color(theme.muted_foreground)
            .truncate()
            .min_w(0.0);
        let words = col()
            .grow(1.0)
            .min_w(0.0)
            .items_stretch()
            .child(who)
            .child(subject);
        let is_lit = self.is_lit(&id);
        self.row(&id, &spoken, Action::Open(key))
            .child(self.icon(&MAIL, is_lit).self_start().mt(2.0))
            .child(words)
            .children(shows_account.then(|| account_chip(ui, look, &thread.account_id)))
            .child(text(date).font(font::tabular(font::XS)).color(ink))
    }
}
