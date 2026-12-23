//! A field that collects several values as pills, with suggestions under it:
//! the recipients of a message.
//!
//! What the values mean stays with the caller. The field only says that one
//! was chosen or removed, and that the text changed.

use crate::font;
use crate::icons::lucide::X;
use crate::island::still;
use crate::look::Look;
use crate::popup::popup_frame;
use crate::theme::pct;
use crate::ui::input::{Input, put_text};
use crate::ui::picks::{Highlight, Pick, moved, row_key, step_for};
use crate::ui::popup_list::list_panel;
use crate::ui::{Lens, Run};
use rune::{Align, El, Key, KeyEvent, Mods, Side, TextEdit, Tx, col, icon, row, text};
use std::rc::Rc;

/// Room for the caret after the text of a field that is only as wide as that.
const CARET_ROOM: f32 = 2.0;

/// The text being typed, whether suggestions are wanted, and which is lit.
pub struct ComboboxState {
    pub query: TextEdit,
    pub highlight: Highlight,
    wanted: bool,
}

impl Default for ComboboxState {
    fn default() -> Self {
        Self {
            query: TextEdit::new(""),
            highlight: Highlight::default(),
            wanted: false,
        }
    }
}

impl ComboboxState {
    /// Whether the list shows, given how many suggestions there are.
    pub fn is_open(&self, suggestions: usize) -> bool {
        self.wanted && suggestions > 0
    }

    pub fn open(&mut self) {
        self.wanted = true;
    }

    pub fn close(&mut self) {
        self.wanted = false;
        self.highlight.reset();
    }

    /// Takes the text out, once it became a value.
    pub fn clear(&mut self) {
        put_text(&mut self.query, "");
        self.close();
    }

    /// The id of the lit suggestion, of those there are.
    pub fn lit<'a>(&'a self, ids: impl IntoIterator<Item = &'a str>) -> Option<String> {
        let rows: Vec<_> = ids.into_iter().map(|id| (id.to_owned(), false)).collect();
        if !self.is_open(rows.len()) {
            return None;
        }
        self.highlight.among(&rows).map(str::to_owned)
    }
}

type ById<S> = Rc<dyn Fn(&mut S, &str, &mut Tx)>;
type KeyRun<S> = Rc<dyn Fn(&mut S, &KeyEvent, Option<&str>, &mut Tx) -> bool>;

pub struct Combobox<S> {
    key: String,
    name: String,
    values: Vec<String>,
    suggestions: Vec<Pick<S>>,
    hint: Option<El>,
    placeholder: String,
    description: Option<String>,
    invalid: bool,
    disabled: bool,
    autofocus: bool,
    choose: Option<ById<S>>,
    remove: Option<ById<S>>,
    query: Option<Run<S>>,
    blur: Option<Run<S>>,
    keys: Option<KeyRun<S>>,
}

impl<S: 'static> Combobox<S> {
    /// `name` is the field's label, which the caller draws beside it.
    pub fn new(key: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            name: name.into(),
            values: Vec::new(),
            suggestions: Vec::new(),
            hint: None,
            placeholder: String::new(),
            description: None,
            invalid: false,
            disabled: false,
            autofocus: false,
            choose: None,
            remove: None,
            query: None,
            blur: None,
            keys: None,
        }
    }

    pub fn values<T: Into<String>>(mut self, values: impl IntoIterator<Item = T>) -> Self {
        self.values = values.into_iter().map(Into::into).collect();
        self
    }

    pub fn suggestions(mut self, suggestions: impl IntoIterator<Item = Pick<S>>) -> Self {
        self.suggestions = suggestions.into_iter().collect();
        self
    }

    /// What stands right behind the typed text, as `recipient-hint` does. The
    /// field is then only as wide as its text.
    pub fn hint(mut self, hint: Option<El>) -> Self {
        self.hint = hint;
        self
    }

    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// Why the text is not taken, read out with the field.
    pub fn error(mut self, error: Option<impl Into<String>>) -> Self {
        self.description = error.map(Into::into);
        self.invalid = self.description.is_some();
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn autofocus(mut self) -> Self {
        self.autofocus = true;
        self
    }

    /// A suggestion was chosen. The caller adds it and clears the state.
    pub fn on_choose(mut self, run: impl Fn(&mut S, &str, &mut Tx) + 'static) -> Self {
        self.choose = Some(Rc::new(run));
        self
    }

    /// A pill's X, or Backspace in the empty field for the last one.
    pub fn on_remove(mut self, run: impl Fn(&mut S, &str, &mut Tx) + 'static) -> Self {
        self.remove = Some(Rc::new(run));
        self
    }

    pub fn on_query(mut self, run: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.query = Some(Rc::new(run));
        self
    }

    pub fn on_blur(mut self, run: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.blur = Some(Rc::new(run));
        self
    }

    /// Sees each key of the text field first, with the id of the lit
    /// suggestion; `true` keeps it.
    pub fn on_key(
        mut self,
        run: impl Fn(&mut S, &KeyEvent, Option<&str>, &mut Tx) -> bool + 'static,
    ) -> Self {
        self.keys = Some(Rc::new(run));
        self
    }

    /// Returns the pills and the field, which wrap in the width they get, and
    /// puts the open list into `layer`.
    pub fn build(
        mut self,
        look: Look,
        state: &ComboboxState,
        lens: impl Fn(&mut S) -> &mut ComboboxState + 'static,
        layer: &mut Vec<El>,
    ) -> El {
        let lens: Lens<S, ComboboxState> = Rc::new(lens);
        let list_key = format!("{}-list", self.key);
        let rows: Rc<[(String, bool)]> = self.suggestions.iter().map(Pick::entry).collect();
        let open = state.is_open(rows.len()) && !self.disabled;
        let lit = open
            .then(|| state.highlight.among(&rows).map(str::to_owned))
            .flatten();

        let mut field = row()
            .key(field_key(&self.key))
            .flex_wrap()
            .items_center()
            .gap(4.0)
            .grow(1.0)
            .shrink()
            .min_w(0.0);
        for at in 0..self.values.len() {
            field = field.child(self.pill(look, at));
        }
        let mut input = self
            .input(look, state, &lens, &rows, &list_key)
            .role("combobox")
            .expanded(open)
            .controls(list_key.clone());
        if let Some(lit) = &lit {
            input = input.active_descendant(row_key(&list_key, lit));
        }
        // A text field has no width of its own, so before a hint a copy of its text gives it one.
        // The box around it stays the same, or the field would lose the focus as the hint comes.
        let copy = text(state.query.text.clone())
            .font(font::SM)
            .opacity(0.0)
            .inert()
            .a11y_hidden()
            .pr(CARET_ROOM);
        let place = row()
            .key("typed")
            .h(24.0)
            .items_center()
            .child(copy)
            .child(input.absolute(0.0, 0.0).w_full());
        let place = match self.hint {
            Some(_) => place.shrink(),
            None => place.grow(1.0).shrink().min_w(128.0).clip_x(),
        };
        field = field
            .child(place)
            .children(self.hint.take().map(|hint| hint.key("hint")));

        if open {
            let choose = self.choose.clone();
            let highlight: Lens<S, Highlight> = {
                let lens = Rc::clone(&lens);
                Rc::new(move |s| &mut lens(s).highlight)
            };
            let picks = std::mem::take(&mut self.suggestions);
            let rows = col()
                .items_stretch()
                .children(picks.into_iter().map(|pick| {
                    let is_lit = lit.as_deref() == Some(pick.id.as_str());
                    let (id, choose) = (pick.id.clone(), choose.clone());
                    let run: Run<S> = Rc::new(move |s, tx| {
                        if let Some(choose) = &choose {
                            choose(s, &id, tx);
                        }
                    });
                    pick.build(look, &list_key, is_lit, &highlight, &run)
                }));
            layer.push(
                popup_frame(look, Side::Bottom, Align::Start)
                    .key(list_key.clone())
                    .role("listbox")
                    .label(self.name.clone())
                    .preserve_focus_on_press(true)
                    .child(still(list_panel(look, rows).min_w(256.0)))
                    .anchored_fit(field_key(&self.key), Side::Bottom, Align::Start, 4.0),
            );
        }
        field
    }

    fn input(
        &self,
        look: Look,
        state: &ComboboxState,
        lens: &Lens<S, ComboboxState>,
        rows: &Rc<[(String, bool)]>,
        list_key: &str,
    ) -> El {
        let (edited, changed, left, keyed) = (
            Rc::clone(lens),
            Rc::clone(lens),
            Rc::clone(lens),
            Rc::clone(lens),
        );
        let (query, blur, keys) = (self.query.clone(), self.blur.clone(), self.keys.clone());
        let (choose, remove) = (self.choose.clone(), self.remove.clone());
        let (rows, scope) = (Rc::clone(rows), list_key.to_owned());
        let last = self.values.last().cloned();
        let last_pill = last.as_ref().map(|value| pill_key(&self.key, value));
        let mut input = Input::new(self.key.clone(), &state.query)
            .name(self.name.clone())
            .placeholder(self.placeholder.clone())
            .font(font::SM)
            .invalid(self.invalid)
            .disabled(self.disabled)
            .on_edit(move |s: &mut S| &mut edited(s).query)
            .on_change(move |s: &mut S, tx: &mut Tx| {
                let state = changed(s);
                state.highlight.reset();
                state.wanted = !state.query.text.is_empty();
                if let Some(query) = &query {
                    query(s, tx);
                }
            })
            .on_blur(move |s: &mut S, tx: &mut Tx| {
                left(s).close();
                if let Some(blur) = &blur {
                    blur(s, tx);
                }
            })
            .on_key(move |s: &mut S, event: &KeyEvent, tx: &mut Tx| {
                let state = keyed(s);
                let open = state.is_open(rows.len());
                let lit = open
                    .then(|| state.highlight.among(&rows).map(str::to_owned))
                    .flatten();
                if let Some(keys) = &keys
                    && keys(s, event, lit.as_deref(), tx)
                {
                    return true;
                }
                if let Some(step) = step_for(event) {
                    let state = keyed(s);
                    if open {
                        if let Some(to) = moved(&rows, lit.as_deref(), step, true) {
                            tx.scroll_into_view_in(scope.clone(), row_key(&scope, &to));
                            state.highlight.set(to);
                        }
                    } else {
                        state.open();
                        if event.key == Key::Up
                            && let Some((id, _)) = rows.last()
                        {
                            state.highlight.set(id.clone());
                        }
                    }
                    return true;
                }
                let plain = event.mods == Mods::default();
                let at_start = {
                    let query = &keyed(s).query;
                    query.focus == 0 && query.anchor == 0
                };
                match event.key {
                    Key::Enter => {
                        if let (Some(lit), Some(choose)) = (&lit, &choose) {
                            choose(s, lit, tx);
                            return true;
                        }
                        false
                    }
                    Key::Escape if open => {
                        keyed(s).close();
                        true
                    }
                    Key::Backspace if plain && keyed(s).query.text.is_empty() => {
                        if let (Some(last), Some(remove)) = (&last, &remove) {
                            remove(s, last, tx);
                            return true;
                        }
                        false
                    }
                    Key::Left if plain && at_start => match &last_pill {
                        Some(pill) => {
                            tx.focus(pill.clone(), true);
                            true
                        }
                        None => false,
                    },
                    _ => false,
                }
            });
        if self.autofocus {
            input = input.autofocus();
        }
        input.bare(look).h(24.0).align_y(Align::Center)
    }

    /// One value. It can be reached with the arrow keys from the text field,
    /// and removed with Backspace or Delete.
    fn pill(&self, look: Look, at: usize) -> El {
        let theme = look.theme;
        let value = &self.values[at];
        let here = pill_key(&self.key, value);
        let neighbour = |at: Option<usize>| {
            at.and_then(|at| self.values.get(at))
                .map(|value| pill_key(&self.key, value))
        };
        let before = neighbour(at.checked_sub(1));
        let after = neighbour(Some(at + 1)).unwrap_or_else(|| self.key.clone());
        let first = neighbour(Some(0)).unwrap_or_else(|| here.clone());
        let last = neighbour(self.values.len().checked_sub(1)).unwrap_or_else(|| here.clone());
        let (by_key, by_press) = (self.remove.clone(), self.remove.clone());
        let (key_value, press_value) = (value.clone(), value.clone());
        let (next, field) = (after.clone(), self.key.clone());
        let mut pill = row()
            .key(here.clone())
            .h(24.0)
            .max_w(256.0)
            .min_w(0.0)
            .items_center()
            .gap(4.0)
            .pl(10.0)
            .pr(6.0)
            .radius(12.0)
            .fill(theme.secondary)
            .role("option")
            .label(value.clone())
            .focus_ring(2.0, 0.0, theme.ring)
            .child(
                text(value.clone())
                    .font(font::medium(font::XS))
                    .color(theme.secondary_foreground)
                    .truncate()
                    .shrink()
                    .min_w(0.0)
                    .a11y_hidden(),
            );
        if !self.disabled {
            pill = pill
                .focusable(true)
                .on_key(move |s: &mut S, event: &KeyEvent, tx: &mut Tx| {
                    if event.mods != Mods::default() {
                        return false;
                    }
                    let to = match event.key {
                        Key::Left => before.as_ref().unwrap_or(&here),
                        Key::Right => &after,
                        Key::Home => &first,
                        Key::End => &last,
                        Key::Backspace | Key::Delete => {
                            if let Some(remove) = &by_key {
                                tx.focus(next.clone(), true);
                                remove(s, &key_value, tx);
                            }
                            return true;
                        }
                        _ => return false,
                    };
                    tx.focus(to.clone(), true);
                    true
                });
        }
        let remove = row()
            .w(14.0)
            .h(14.0)
            .center()
            .radius(7.0)
            .role("button")
            .label(format!("Remove {value}"))
            .focusable(false)
            .disabled(self.disabled)
            .hover_fill(pct(theme.foreground, 0.1))
            .on_press(move |s: &mut S, tx: &mut Tx| {
                if let Some(remove) = &by_press {
                    tx.focus(field.clone(), false);
                    remove(s, &press_value, tx);
                }
            })
            .child(
                icon(&X, 10.0)
                    .color(theme.secondary_foreground)
                    .a11y_hidden(),
            );
        still(pill.child(remove))
    }
}

fn field_key(key: &str) -> String {
    format!("{key}-field")
}

fn pill_key(key: &str, value: &str) -> String {
    format!("{key}-value-{value}")
}
