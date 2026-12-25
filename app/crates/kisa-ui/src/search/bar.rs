//! The search bar: a field for the query over the list of what it offers and finds.

use super::asking::{self, Asking};
use super::completions::{Completes, Completions, completions, field_name, role};
use super::list::{self, Action, Item};
use super::query::{Query, describe_scope};
use super::run::{self, Found, Senders, Which};
use super::words::{self, Reading};
use super::{close, request};
use crate::hotkeys::{self, Command};
use crate::nav::{self, INBOX, is_same_place, place_name};
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{SearchFilter, SenderSuggestionRequest};
use kisa_kit::icons::{self, lucide::ARROW_DOWN, lucide::ARROW_UP, lucide::SEARCH, lucide::X};
use kisa_kit::motion::secs;
use kisa_kit::paint::{hairline, radius, shadow, shadows};
use kisa_kit::popup::{dialog_backdrop, dialog_panel};
use kisa_kit::scroll_fade::{EdgeFades, FadeSize, scroll_fade_x};
use kisa_kit::theme::pct;
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::input::{Input, put_text};
use kisa_kit::{Look, font};
use rune::{
    Color, Cx, El, Key, KeyEvent, Mods, Shadow, TextEdit, Transition, Tx, Vec2, col, el, row, text,
};
use rune_headless::Dialog;

pub(super) const FIELD: &str = "search-field";
const PANEL: &str = "search-panel";
const WIDTH: f32 = 640.0;
/// What stays free beside the bar in a narrow window.
const MARGIN: f32 = 32.0;
/// How far down the window it hangs.
const TOP: f32 = 0.14;
/// As high as the bar opens. It grows from its middle, which has to be known before it is laid out.
const HEIGHT: f32 = 389.0;
/// Enough to know the one looked for. The mailbox's list holds the rest.
const MOST_FOUND: u32 = 8;
/// An account hears from far more than a screenful of people, and the list scrolls.
const MOST_SENDERS: u32 = 50;

#[derive(Default)]
pub(super) struct Bar {
    pub edit: TextEdit,
    filters: Vec<SearchFilter>,
    /// The row that was lit last. While it is gone the first one is.
    pub lit: Option<String>,
    pub found: Found,
    pub senders: Senders,
    pub reading: Reading,
    pub asking: Asking,
    pills: EdgeFades,
    pub fades: EdgeFades,
}

impl Bar {
    pub fn new(query: Query) -> Self {
        Self {
            edit: TextEdit::new(query.text),
            filters: query.filters,
            ..Self::default()
        }
    }

    pub fn query(&self) -> Query {
        Query {
            filters: self.filters.clone(),
            text: self.edit.text.clone(),
        }
    }

    pub fn set(&mut self, query: Query) {
        self.filters = query.filters;
        if self.edit.text != query.text {
            put_text(&mut self.edit, query.text);
        }
    }

    pub fn completions(&self, ui: &Ui, query: &Query) -> Completions {
        let draft = query.draft();
        let senders = self.senders.get();
        let dates = ui.clock.dates();
        let today = dates.day(ui.clock.now());
        completions(draft.as_ref(), &query.text, senders, &dates, today)
    }
}

/// An empty bar lists the filters, and no mail.
pub(super) fn can_search(live: &Query) -> bool {
    !live.is_empty() && live.is_ready()
}

fn change(ui: &mut Ui, edit: impl FnOnce(&mut Query)) {
    let bar = &mut ui.main_mut().search.bar;
    let mut query = bar.query();
    edit(&mut query);
    bar.set(query);
    bar.reading.text_changed(&bar.edit.text);
    asking::text_changed(ui);
    update(ui);
}

/// What typing does after each letter.
#[cfg(feature = "scenes")]
pub(super) fn take_filters(ui: &mut Ui) {
    change(ui, Query::take_filters);
}

/// Searches for what the bar holds now.
pub(super) fn update(ui: &mut Ui) {
    if !super::is_open(ui) {
        return;
    }
    let query = ui.main().search.bar.query();
    let live = query.live();
    let senders = query.draft().and_then(|draft| {
        Some(SenderSuggestionRequest {
            account_ids: nav::scope(ui),
            limit: Some(MOST_SENDERS),
            role: Some(role(draft.field)?),
            query: Some(draft.value),
        })
    });
    let mail = can_search(&live).then(|| request(ui, live, MOST_FOUND));
    run::search(ui, Which::Bar, mail);
    run::suggest(ui, senders);
}

pub(super) fn act(ui: &mut Ui, action: Action, tx: &mut Tx) {
    match action {
        Action::Complete(Completes::Field(field)) => change(ui, |query| {
            query.drop_draft();
            query.text.push_str(field.as_str());
            query.text.push(':');
        }),
        Action::Complete(Completes::Filter(filter)) => change(ui, |query| {
            query.drop_draft();
            query.add(filter);
        }),
        Action::ShowAll => {
            let query = ui.main().search.bar.query();
            super::show_all(ui, query, tx);
        }
        Action::ReadWords => hotkeys::run(ui, MAIN, Command::SearchReadWords, tx),
        Action::RestoreWords => words::restore(ui),
        Action::Ask => hotkeys::run(ui, MAIN, Command::SearchAskMailbox, tx),
        Action::LeaveQuestion => asking::leave(ui),
        Action::Open(key) => super::open_thread(ui, key, tx),
        Action::Clear => super::clear(ui, tx),
    }
}

fn remove_filter(ui: &mut Ui, at: usize) {
    change(ui, |query| {
        if at < query.filters.len() {
            query.filters.remove(at);
        }
    });
}

fn key_pressed(ui: &mut Ui, event: &KeyEvent, tx: &mut Tx) -> bool {
    let bar = &ui.main().search.bar;
    if let Some(step) = step(event) {
        let items = list::items(&list::sections(ui, bar, &bar.query()));
        if let Some(to) = moved(&items, bar.lit.as_deref(), step) {
            tx.scroll_into_view_in(list::LIST, list::row_key(&to));
            ui.main_mut().search.bar.lit = Some(to);
        }
        return true;
    }
    match event.key {
        Key::Escape => {
            close(ui);
            true
        }
        Key::Enter if event.mods == Mods::default() => {
            let items = list::items(&list::sections(ui, bar, &bar.query()));
            let lit = list::lit(&items, bar.lit.as_deref());
            let action = items
                .iter()
                .find(|item| Some(item.id.as_str()) == lit)
                .map(|item| item.action.clone());
            if let Some(action) = action {
                act(ui, action, tx);
            }
            true
        }
        Key::Backspace if bar.edit.text.is_empty() && !bar.filters.is_empty() => {
            let last = bar.filters.len() - 1;
            remove_filter(ui, last);
            true
        }
        _ => false,
    }
}

/// How far a key moves the light. Beyond an end it stays there.
fn step(event: &KeyEvent) -> Option<isize> {
    let mods = event.mods;
    match &event.key {
        Key::Down if mods.cmd => Some(isize::MAX),
        Key::Up if mods.cmd => Some(isize::MIN),
        Key::Down => Some(1),
        Key::Up => Some(-1),
        Key::PageDown => Some(10),
        Key::PageUp => Some(-10),
        Key::Text(text) if mods.ctrl && !mods.cmd && !mods.alt && !mods.shift => {
            match text.as_str() {
                "n" => Some(1),
                "p" => Some(-1),
                _ => None,
            }
        }
        _ => None,
    }
}

fn moved(items: &[Item], from: Option<&str>, step: isize) -> Option<String> {
    let last = items.len().checked_sub(1)?;
    let from = list::lit(items, from)?;
    let at = items.iter().position(|item| item.id == from)?;
    let to = at.saturating_add_signed(step).min(last);
    Some(items[to].id.clone())
}

// ---------------------------------------------------------------- Drawing

pub(super) fn view(ui: &Ui, look: Look, cx: &mut Cx<Ui>, layer: &mut Vec<El>) {
    let bar = &ui.main().search.bar;
    let theme = look.theme;
    let (wide, high) = look.window;
    let top = (high * TOP).round();
    let query = bar.query();
    let sections = list::sections(ui, bar, &query);
    let items = list::items(&sections);
    let lit = list::lit(&items, bar.lit.as_deref());

    let shade = Shadow {
        color: Color::BLACK.alpha(0.4),
        ..shadow::XL2[0]
    };
    let panel = col()
        .items_stretch()
        .w(WIDTH.min(wide - MARGIN))
        .max_h(high - top)
        .radius(radius::XL)
        .fill(theme.popover)
        .child(Dialog::focus_shield())
        .child(field(ui, look, bar, lit))
        .children(asking::view(look, &bar.asking))
        .children(list::hint(look, &sections))
        .child(list::view(ui, look, bar, &query, &sections, lit))
        .child(foot(ui, look, bar));
    let panel = hairline(shadows(panel, &[shade]), theme.foreground);

    let height = cx.layout_size(PANEL).map_or(HEIGHT, |[_, height]| height);
    let middle = Vec2::new(0.5, (top + height / 2.0) / high.max(1.0));
    let curve = look.motion.css_transition(secs::POPUP);
    let hung = col()
        .items_center()
        .pt(top)
        .animated_changes()
        .transition(Transition::scale_anchor(0.95, middle))
        .transition_motion(curve, curve);
    Dialog::new("search")
        .open(true)
        .content_key(PANEL)
        .label("Find mail")
        .description("Find a conversation, or show every result in the mailbox.")
        .click_outside(true)
        .scrim(dialog_backdrop(look))
        .layer_box(hung)
        .content(hotkeys::listen(dialog_panel(panel), MAIN))
        .on_close_tx(|ui: &mut Ui, _: &mut Tx| close(ui))
        .build(layer);
}

fn field(ui: &Ui, look: Look, bar: &Bar, lit: Option<&str>) -> El {
    let theme = look.theme;
    let place = ui.main().nav.place();
    let placeholder = if is_same_place(place, &INBOX) {
        "Search all mail".to_owned()
    } else {
        format!("Search {}", place_name(place))
    };
    let mut input = Input::new(FIELD, &bar.edit)
        .name(Command::AppSearchMail.label())
        .placeholder(placeholder)
        .font(font::BASE)
        .autofocus()
        .on_edit(|ui: &mut Ui| &mut ui.main_mut().search.bar.edit)
        .on_change(|ui: &mut Ui, _| change(ui, Query::take_filters))
        .on_key(key_pressed)
        .bare(look)
        .min_w(96.0)
        .role("combobox")
        .expanded(true)
        .controls(list::LIST);
    if let Some(lit) = lit {
        input = input.active_descendant(list::row_key(lit));
    }
    row()
        .h(56.0)
        .w_full()
        .px(16.0)
        .gap(12.0)
        .items_center()
        .child(
            icons::stroke(&SEARCH, 16.0, 2.0)
                .color(theme.muted_foreground)
                .a11y_hidden(),
        )
        .children((!bar.filters.is_empty()).then(|| pills(look, bar)))
        .child(input)
}

fn pills(look: Look, bar: &Bar) -> El {
    let pills = bar
        .filters
        .iter()
        .enumerate()
        .map(|(at, filter)| pill(look, at, filter));
    let line = row()
        .key("search-filters")
        .max_w_frac(0.5)
        .items_center()
        .gap(4.0)
        .scroll_x()
        .children(pills);
    scroll_fade_x(look, line, bar.pills, [FadeSize::Auto; 2], |ui: &mut Ui| {
        &mut ui.main_mut().search.bar.pills
    })
}

fn pill(look: Look, at: usize, filter: &SearchFilter) -> El {
    let theme = look.theme;
    let curve = look.motion.css_transition(secs::DEFAULT);
    let remove = Button::new(format!("search-filter-{at}"))
        .name(format!(
            "Remove {}:{} filter",
            filter.field.as_str(),
            filter.value
        ))
        .variant(Variant::Ghost)
        .size(Size::Xs)
        .height(20.0)
        .px(4.0)
        .corners([10.0; 4])
        .steady()
        .start(
            icons::stroke(&X, 12.0, 2.0)
                .color(theme.muted_foreground)
                .group_color(theme.foreground)
                .group_motion(curve, curve),
        )
        .on_press(move |ui: &mut Ui, tx: &mut Tx| {
            remove_filter(ui, at);
            tx.focus(FIELD, false);
        })
        .build(look)
        .hover_fill(pct(theme.foreground, 0.1));
    row()
        .h(24.0)
        .radius(12.0)
        .pl(8.0)
        .pr(2.0)
        .gap(4.0)
        .items_center()
        .fill(theme.muted)
        .child(
            text(field_name(filter.field))
                .font(font::XS)
                .color(theme.muted_foreground),
        )
        .child(
            text(filter.value.clone())
                .font(font::medium(font::XS))
                .color(theme.foreground)
                .truncate()
                .max_w(192.0),
        )
        .child(remove)
}

/// The list's own keys, which no command has, and the scope: the placeholder goes once one types, and
/// only this line says that a search is limited to unread mail.
fn foot(ui: &Ui, look: Look, bar: &Bar) -> El {
    let theme = look.theme;
    let said = |words: &str| {
        text(words.to_owned())
            .font(font::XS)
            .color(theme.muted_foreground)
    };
    let cap = |face: El| {
        row()
            .h(20.0)
            .min_w(20.0)
            .px(6.0)
            .radius(radius::MD)
            .center()
            .fill(theme.muted)
            .child(face)
    };
    let word = |name: &str| {
        let font = font::medium(font::sized(11.0, font::leading::NORMAL));
        cap(text(name.to_owned())
            .font(font)
            .color(theme.muted_foreground))
    };
    let arrow = |art| cap(icons::stroke(art, 12.0, 2.0).color(theme.muted_foreground));
    let group = |keys: Vec<El>, does: &str| {
        row()
            .items_center()
            .gap(6.0)
            .child(row().items_center().gap(2.0).children(keys))
            .child(said(does))
    };
    // A question is about all mail of the accounts, whatever place is on screen.
    let scope = match asking::shown(&bar.asking) {
        Some(_) => "All mail".to_owned(),
        None => describe_scope(ui.main().nav.place(), ui.prefs.unread_only()),
    };
    let keys = row()
        .items_center()
        .gap(16.0)
        .a11y_hidden()
        .child(group(
            vec![arrow(&ARROW_UP), arrow(&ARROW_DOWN)],
            "Navigate",
        ))
        .child(group(vec![word("Enter")], "Select"))
        .child(group(vec![word("Esc")], "Close"));
    col()
        .w_full()
        .items_stretch()
        .child(el().h(1.0).w_full().fill(theme.border))
        .child(
            row()
                .px(16.0)
                .py(10.0)
                .gap(16.0)
                .items_center()
                .child(keys)
                .child(el().grow(1.0).ml(-16.0))
                .child(
                    row()
                        .shrink()
                        .min_w(0.0)
                        .gap(3.0)
                        .child(said("Searching"))
                        .child(said(&scope).color(theme.foreground).truncate().shrink()),
                ),
        )
}
