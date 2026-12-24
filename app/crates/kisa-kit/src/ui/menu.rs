//! Menus that open from a button, with submenus one inside the other.
//!
//! The menu has no motion of its own: it is there at once and gone at once.

use crate::font;
use crate::icons::lucide::{CHEVRON_DOWN, CHEVRON_RIGHT};
use crate::island::still;
use crate::look::Look;
use crate::ui::button::{Button, Variant};
use crate::ui::popup_list::{
    PADDING, group_label, highlight, list_panel, list_row, list_separator, row_check, row_text,
};
use crate::ui::{Lens, Run};
use rune::{Align, El, HasPopup, Icon, Key, KeyEvent, KeyHandler, Mods, Side, Tx, col, el, icon};
use rune_headless::{Dismiss, MenuAimTracker, scrim_key, trigger_key};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

/// How long the pointer rests on a row before its submenu opens, or the open
/// one closes.
const REST: Duration = Duration::from_millis(100);

/// Whether a menu is open, and which submenus are.
#[derive(Default)]
pub struct MenuState {
    open: bool,
    /// The rows whose submenus are open, from the outside in.
    path: Vec<String>,
    /// Lets the pointer cross other rows on its way into an open submenu.
    aim: Rc<RefCell<MenuAimTracker>>,
}

impl MenuState {
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self) {
        self.open = true;
        self.path.clear();
    }

    pub fn close(&mut self) {
        self.open = false;
        self.path.clear();
    }

    fn enter(&mut self, depth: usize, row: &str) {
        self.path.truncate(depth);
        self.path.push(row.to_owned());
    }

    fn leave(&mut self, depth: usize) {
        self.path.truncate(depth);
    }
}

enum Kind<S> {
    Plain,
    Check(bool),
    Radio(bool),
    Sub(Vec<Entry<S>>, f32),
}

/// One row.
pub struct MenuItem<S> {
    id: String,
    label: String,
    name: Option<String>,
    help: Option<String>,
    icon: Option<&'static Icon>,
    start: Option<El>,
    end: Option<El>,
    kind: Kind<S>,
    disabled: bool,
    closes: Option<bool>,
    select: Option<Run<S>>,
}

impl<S: 'static> MenuItem<S> {
    fn of(id: impl Into<String>, label: impl Into<String>, kind: Kind<S>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            name: None,
            help: None,
            icon: None,
            start: None,
            end: None,
            kind,
            disabled: false,
            closes: None,
            select: None,
        }
    }

    /// `id` tells the row from the others of its menu.
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self::of(id, label, Kind::Plain)
    }

    /// A row that is on or off. Choosing it leaves the menu open.
    pub fn check(id: impl Into<String>, label: impl Into<String>, checked: bool) -> Self {
        Self::of(id, label, Kind::Check(checked))
    }

    /// One of several of which one is chosen. Choosing it leaves the menu open.
    pub fn radio(id: impl Into<String>, label: impl Into<String>, checked: bool) -> Self {
        Self::of(id, label, Kind::Radio(checked))
    }

    /// A row that opens another menu beside it.
    pub fn submenu(
        id: impl Into<String>,
        label: impl Into<String>,
        entries: impl IntoIterator<Item = Entry<S>>,
    ) -> Self {
        Self::of(id, label, Kind::Sub(entries.into_iter().collect(), 128.0))
    }

    /// `min-w-*` of the menu a [`Self::submenu`] opens.
    pub fn submenu_min_width(mut self, points: f32) -> Self {
        if let Kind::Sub(_, width) = &mut self.kind {
            *width = points;
        }
        self
    }

    /// `aria-label`, where the visible label does not say enough.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// The tooltip, `title`.
    pub fn help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    pub fn icon(mut self, art: &'static Icon) -> Self {
        self.icon = Some(art);
        self
    }

    /// Something before the label: a label's dot, a checkbox.
    pub fn start(mut self, start: El) -> Self {
        self.start = Some(start);
        self
    }

    /// Something after the label, which the caller pushes to the end with
    /// `margin_left_auto` if it belongs there.
    pub fn end(mut self, end: El) -> Self {
        self.end = Some(end);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// `closeOnSelect`, against the kind's own habit.
    pub fn closes(mut self, closes: bool) -> Self {
        self.closes = Some(closes);
        self
    }

    pub fn on_select(mut self, run: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.select = Some(Rc::new(run));
        self
    }
}

pub enum Entry<S> {
    Item(Box<MenuItem<S>>),
    /// Rows that belong together under a name.
    Group(String, Vec<MenuItem<S>>),
    Separator,
    /// Something that is not a row, such as a note.
    Note(El),
}

impl<S> From<MenuItem<S>> for Entry<S> {
    fn from(item: MenuItem<S>) -> Self {
        Self::Item(Box::new(item))
    }
}

/// How wide a menu is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MenuWidth {
    /// As its trigger, and at least 128: the default.
    Trigger,
    /// As its rows, `w-fit`.
    Fit,
    Points(f32),
}

pub struct Menu<S> {
    key: String,
    label: Option<String>,
    side: Side,
    align: Align,
    width: MenuWidth,
    entries: Vec<Entry<S>>,
}

impl<S: 'static> Menu<S> {
    pub fn new(key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: None,
            side: Side::Bottom,
            align: Align::Start,
            width: MenuWidth::Trigger,
            entries: Vec::new(),
        }
    }

    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn side(mut self, side: Side) -> Self {
        self.side = side;
        self
    }

    pub fn align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }

    pub fn width(mut self, width: MenuWidth) -> Self {
        self.width = width;
        self
    }

    pub fn item(mut self, item: MenuItem<S>) -> Self {
        self.entries.push(Entry::Item(Box::new(item)));
        self
    }

    pub fn entries(mut self, entries: impl IntoIterator<Item = Entry<S>>) -> Self {
        self.entries.extend(entries);
        self
    }

    pub fn group(
        mut self,
        name: impl Into<String>,
        items: impl IntoIterator<Item = MenuItem<S>>,
    ) -> Self {
        self.entries
            .push(Entry::Group(name.into(), items.into_iter().collect()));
        self
    }

    pub fn separator(mut self) -> Self {
        self.entries.push(Entry::Separator);
        self
    }

    /// Returns the trigger, which the menu gives the key `{key}-trigger`, and
    /// puts the open menu into `layer`.
    pub fn build(
        self,
        look: Look,
        trigger: Button,
        state: &MenuState,
        lens: impl Fn(&mut S) -> &mut MenuState + 'static,
        layer: &mut Vec<El>,
    ) -> El {
        let lens: Lens<S, MenuState> = Rc::new(lens);
        let anchor = trigger_key(&self.key);
        let menu_key = format!("{}-menu", self.key);

        let (first, last) = ends(&self.entries, &menu_key);
        let (toggle, step) = (Rc::clone(&lens), Rc::clone(&lens));
        let (by_key, press_first) = (menu_key.clone(), first.clone());
        let trigger = trigger
            .popup(HasPopup::Menu, state.open)
            .keyed(anchor.clone())
            .on_key(KeyHandler::new(
                move |s: &mut S, key: &KeyEvent, tx: &mut Tx| {
                    let to = match key.key {
                        Key::Down if key.mods == Mods::default() => &first,
                        Key::Up if key.mods == Mods::default() => &last,
                        _ => return false,
                    };
                    step(s).open();
                    tx.focus_when_shown(to.clone().unwrap_or_else(|| by_key.clone()), true);
                    true
                },
            ))
            .on_press(move |s: &mut S, tx: &mut Tx| {
                let menu = toggle(s);
                if menu.open {
                    menu.close();
                } else {
                    menu.open();
                    if tx.by_keys()
                        && let Some(first) = &press_first
                    {
                        tx.focus_when_shown(first.clone(), true);
                    }
                }
            })
            .build(look);

        if state.open {
            self.overlay(look, state, &lens, anchor, menu_key, |_| {}, layer);
        }
        trigger
    }

    /// Puts the menu into `layer`, open at a point of the window. `dismissed` hears that it was
    /// closed without a choice.
    pub fn build_at(
        self,
        look: Look,
        (x, y): (f32, f32),
        state: &MenuState,
        lens: impl Fn(&mut S) -> &mut MenuState + 'static,
        dismissed: impl Fn(&mut Tx) + 'static,
        layer: &mut Vec<El>,
    ) {
        let lens: Lens<S, MenuState> = Rc::new(lens);
        let anchor = trigger_key(&self.key);
        let menu_key = format!("{}-menu", self.key);
        layer.push(
            el().key(anchor.clone())
                .absolute(x, y)
                .size(1.0, 1.0)
                .inert()
                .a11y_hidden(),
        );
        self.overlay(look, state, &lens, anchor, menu_key, dismissed, layer);
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "what `build` and `build_at` have in common"
    )]
    fn overlay(
        self,
        look: Look,
        state: &MenuState,
        lens: &Lens<S, MenuState>,
        anchor: String,
        menu_key: String,
        dismissed: impl Fn(&mut Tx) + 'static,
        layer: &mut Vec<El>,
    ) {
        let mut subs = Vec::new();
        let surface = Surface {
            look,
            state,
            lens,
            depth: 0,
            key: menu_key,
            parent: None,
        }
        .build(self.entries, self.label.as_deref(), &mut subs);
        let surface = match self.width {
            MenuWidth::Trigger => {
                let trigger = rune::memo::window_layout_with(&anchor, |rect| rect[2]);
                surface.w(trigger.unwrap_or(0.0).max(128.0))
            }
            MenuWidth::Fit => surface.min_w(128.0),
            MenuWidth::Points(width) => surface.w(width),
        };
        let close = Rc::clone(lens);
        let surface = Dismiss::modal_tx(scrim_key(&self.key), move |s: &mut S, tx: &mut Tx| {
            close(s).close();
            dismissed(tx);
        })
        .mount_anchored(surface.focus_return(&anchor), &anchor, layer)
        .anchored_fit(anchor, self.side, self.align, 4.0);
        layer.push(surface);
        layer.extend(subs);
    }
}

fn item_key(menu: &str, id: &str) -> String {
    format!("{menu}-{id}")
}

/// The keys of the first and the last row.
fn ends<S>(entries: &[Entry<S>], menu: &str) -> (Option<String>, Option<String>) {
    let mut ids = entries.iter().flat_map(|entry| match entry {
        Entry::Item(item) => std::slice::from_ref(&**item),
        Entry::Group(_, items) => items.as_slice(),
        Entry::Separator | Entry::Note(_) => &[],
    });
    let first = ids.next().map(|item| item_key(menu, &item.id));
    let last = ids
        .last()
        .map(|item| item_key(menu, &item.id))
        .or_else(|| first.clone());
    (first, last)
}

/// One open menu, the outermost or one inside another.
struct Surface<'a, S> {
    look: Look,
    state: &'a MenuState,
    lens: &'a Lens<S, MenuState>,
    depth: usize,
    key: String,
    parent: Option<String>,
}

impl<S: 'static> Surface<'_, S> {
    fn build(self, entries: Vec<Entry<S>>, label: Option<&str>, layer: &mut Vec<El>) -> El {
        let look = self.look;
        let opened = self.state.path.get(self.depth);
        self.state.aim.borrow_mut().sync_open_submenu(
            &self.key,
            opened
                .map(|row| submenu_key(&item_key(&self.key, row)))
                .as_deref(),
        );
        let has_subs = entries
            .iter()
            .any(|entry| matches!(entry, Entry::Item(item) if matches!(item.kind, Kind::Sub(..))));

        let mut rows = col().items_stretch();
        for (at, entry) in entries.into_iter().enumerate() {
            rows = rows.child(match entry {
                Entry::Item(item) => self.row(*item, has_subs, layer),
                Entry::Group(name, items) => col()
                    .key(format!("group-{at}"))
                    .items_stretch()
                    .role("group")
                    .label(name.clone())
                    .child(group_label(look, &name))
                    .children(
                        items
                            .into_iter()
                            .map(|item| self.row(item, has_subs, layer)),
                    ),
                Entry::Separator => list_separator(look).key(format!("separator-{at}")),
                Entry::Note(note) => note,
            });
        }

        let mut surface = list_panel(look, rows)
            .key(self.key.clone())
            .role("menu")
            .focus_group()
            .focus_group_wrap(true)
            .instant_changes()
            .transition(rune::Transition::none());
        if let Some(label) = label {
            surface = surface.label(label);
        }
        if !has_subs && self.parent.is_none() {
            return surface;
        }
        let (laid, moved) = (Rc::clone(&self.state.aim), Rc::clone(&self.state.aim));
        let (laid_key, moved_key, parent) = (self.key.clone(), self.key, self.parent);
        surface
            .on_layout_any(move |rect, tx| {
                laid.borrow_mut().record_layout(&laid_key, rect);
                tx.live_only();
            })
            .on_pointer_move_any(move |at, tx| {
                moved.borrow_mut().record_pointer_move(
                    &moved_key,
                    parent.as_deref(),
                    [at.window_x, at.window_y],
                    tx.clock(),
                );
                tx.live_only();
            })
    }

    fn row(&self, item: MenuItem<S>, has_subs: bool, layer: &mut Vec<El>) -> El {
        let look = self.look;
        let key = item_key(&self.key, &item.id);
        let opened = self.state.path.get(self.depth) == Some(&item.id);
        let ink = look.theme.popover_foreground;

        let mut face = list_row(look);
        if let Some(art) = item.icon {
            face = face.child(icon(art, 14.0).color(ink).a11y_hidden());
        }
        face = face
            .children(item.start.map(El::a11y_hidden))
            .child(row_text(look, item.label.clone()))
            .children(item.end.map(El::a11y_hidden));

        let mut wired = rune_headless::MenuItem::new(
            &key,
            item.name.clone().unwrap_or_else(|| item.label.clone()),
        )
        .aria_disabled(item.disabled);
        if let Some(help) = item.help {
            wired = wired.help(help);
        }
        match &item.kind {
            Kind::Plain => {}
            Kind::Check(on) | Kind::Radio(on) => {
                face = face.pr(32.0);
                if *on {
                    face = face.child(row_check(look));
                }
                wired = if matches!(item.kind, Kind::Check(_)) {
                    wired.checked(*on)
                } else {
                    wired.radio(*on)
                };
            }
            Kind::Sub(..) => {
                face = face
                    .child(el().grow(1.0))
                    .child(icon(&CHEVRON_RIGHT, 14.0).color(ink).a11y_hidden());
                if opened {
                    face = face.fill(highlight(look));
                }
                wired = wired.expanded(opened).has_popup(HasPopup::Menu);
            }
        }
        if item.disabled {
            face = face.opacity(0.5);
        }
        let mut row = still(wired.visual(face).build_menu_item(key.clone(), false));

        let opens = matches!(item.kind, Kind::Sub(..)) && !item.disabled;
        if has_subs {
            row = self.follow_pointer(row, opens.then(|| item.id.clone()), opened);
        }
        if item.disabled {
            return row;
        }
        match item.kind {
            Kind::Sub(entries, min_width) => self.submenu(
                row,
                key,
                &item.id,
                &item.label,
                entries,
                min_width,
                opened,
                layer,
            ),
            kind => {
                let closes = item.closes.unwrap_or(matches!(kind, Kind::Plain));
                let lens = Rc::clone(self.lens);
                let select = item.select;
                row.on_press(move |s: &mut S, tx: &mut Tx| {
                    if closes {
                        lens(s).close();
                    }
                    if let Some(select) = &select {
                        select(s, tx);
                    }
                })
            }
        }
    }

    /// A pointer resting on a row closes the submenu of any other, and opens
    /// the row's own if it has one.
    fn follow_pointer(&self, row: El, opens: Option<String>, opened: bool) -> El {
        let lens = Rc::clone(self.lens);
        let (aim, menu, depth) = (Rc::clone(&self.state.aim), self.key.clone(), self.depth);
        let other = self
            .state
            .path
            .get(depth)
            .filter(|_| !opened)
            .map(|id| submenu_key(&item_key(&menu, id)));
        row.hover_delays(REST, Duration::ZERO).on_hover_change(
            move |s: &mut S, inside, tx: &mut Tx| {
                if !inside || (other.is_none() && (opened || opens.is_none())) {
                    tx.live_only();
                    return;
                }
                let grace = other
                    .as_ref()
                    .and_then(|other| aim.borrow_mut().remaining_grace(&menu, other, tx.clock()));
                if let Some(grace) = grace {
                    tx.defer_hover_enter(grace);
                    tx.live_only();
                    return;
                }
                match &opens {
                    Some(id) => lens(s).enter(depth, id),
                    None => lens(s).leave(depth),
                }
            },
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the parts of one row, taken apart"
    )]
    fn submenu(
        &self,
        row: El,
        row_key: String,
        id: &str,
        label: &str,
        entries: Vec<Entry<S>>,
        min_width: f32,
        opened: bool,
        layer: &mut Vec<El>,
    ) -> El {
        let depth = self.depth;
        let sub_key = submenu_key(&row_key);
        let edge = format!("{row_key}-edge");
        let first = ends(&entries, &sub_key)
            .0
            .unwrap_or_else(|| sub_key.clone());

        if opened {
            let mut deeper = Vec::new();
            let surface = Surface {
                look: self.look,
                state: self.state,
                lens: self.lens,
                depth: depth + 1,
                key: sub_key,
                parent: Some(self.key.clone()),
            }
            .build(entries, Some(label), &mut deeper);
            let lens = Rc::clone(self.lens);
            let back = row_key;
            layer.push(
                surface
                    .min_w(min_width)
                    .on_key(move |s: &mut S, key: &KeyEvent, tx: &mut Tx| {
                        let leaves = key.mods == Mods::default()
                            && matches!(key.key, Key::Left | Key::Escape);
                        if leaves {
                            tx.focus(back.clone(), true);
                            lens(s).leave(depth);
                        }
                        leaves
                    })
                    .anchored_fit(edge.clone(), Side::Right, Align::Start, 4.0),
            );
            layer.extend(deeper);
        }

        // The submenu's first row stands level with this one, so its panel
        // starts a padding higher.
        let row = row.child(
            el().key(edge)
                .pin(Some(0.0), Some(-PADDING), Some(0.0), Some(0.0))
                .inert()
                .a11y_hidden(),
        );
        let (by_key, by_press) = (Rc::clone(self.lens), Rc::clone(self.lens));
        let (key_id, press_id) = (id.to_owned(), id.to_owned());
        let key_first = first.clone();
        row.on_key(move |s: &mut S, key: &KeyEvent, tx: &mut Tx| {
            if key.key != Key::Right || key.mods != Mods::default() {
                return false;
            }
            tx.focus_when_shown(key_first.clone(), true);
            by_key(s).enter(depth, &key_id);
            true
        })
        .on_press(move |s: &mut S, tx: &mut Tx| {
            if tx.press_point().is_none() {
                tx.focus_when_shown(first.clone(), true);
            }
            by_press(s).enter(depth, &press_id);
        })
    }
}

fn submenu_key(row: &str) -> String {
    format!("{row}-menu")
}

/// The button of a setting that is chosen from a menu: the value, and a muted
/// chevron.
pub fn value_button(look: Look, name: impl Into<String>, value: impl Into<String>) -> Button {
    Button::new("value")
        .variant(Variant::Secondary)
        .name(name)
        .label(value)
        .font(font::XS_RELAXED)
        .gap(12.0)
        .truncate()
        .end(icon(&CHEVRON_DOWN, 14.0).color(look.theme.muted_foreground))
}
