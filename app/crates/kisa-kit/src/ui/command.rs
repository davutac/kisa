//! A search field over a list of what it finds, and Enter runs the lit row:
//! the search bar, the stash and template pickers, the settings search.

use crate::font;
use crate::icons;
use crate::icons::lucide::SEARCH;
use crate::island::still;
use crate::look::Look;
use crate::paint::radius;
use crate::ui::input::Input;
use crate::ui::picks::{Highlight, Pick, moved, row_key, step_for};
use crate::ui::surface::field_fill;
use crate::ui::{Lens, Run};
use rune::{El, Key, KeyEvent, Mods, ScrollSpec, TextEdit, TextStyle, Tx, col, row, text};
use std::rc::Rc;

/// What was typed, and which row is lit.
pub struct CommandState {
    pub query: TextEdit,
    pub highlight: Highlight,
}

impl Default for CommandState {
    fn default() -> Self {
        Self {
            query: TextEdit::new(""),
            highlight: Highlight::default(),
        }
    }
}

impl CommandState {
    /// Empty again, for the next time it opens.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

struct Group<S> {
    label: Option<String>,
    picks: Vec<Pick<S>>,
}

type KeyRun<S> = Rc<dyn Fn(&mut S, &KeyEvent, Option<&str>, &mut Tx) -> bool>;

pub struct Command<S> {
    key: String,
    name: String,
    placeholder: String,
    empty: Option<String>,
    groups: Vec<Group<S>>,
    max_height: Option<f32>,
    font: Option<TextStyle>,
    autofocus: bool,
    query: Option<Run<S>>,
    escape: Option<Run<S>>,
    keys: Option<KeyRun<S>>,
}

/// The two halves of a [`Command`], for a layout of the caller's own.
pub struct CommandParts {
    /// The editor alone, without a box around it.
    pub input: El,
    pub list: El,
}

impl<S: 'static> Command<S> {
    /// `name` is what the field searches: "Search stashes".
    pub fn new(key: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            name: name.into(),
            placeholder: String::new(),
            empty: None,
            groups: Vec::new(),
            max_height: Some(288.0),
            font: None,
            autofocus: true,
            query: None,
            escape: None,
            keys: None,
        }
    }

    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// Stands in for the rows while there are none.
    pub fn empty(mut self, empty: impl Into<String>) -> Self {
        self.empty = Some(empty.into());
        self
    }

    /// Rows without a name over them.
    pub fn picks(mut self, picks: impl IntoIterator<Item = Pick<S>>) -> Self {
        self.groups.push(Group {
            label: None,
            picks: picks.into_iter().collect(),
        });
        self
    }

    pub fn group(
        mut self,
        label: impl Into<String>,
        picks: impl IntoIterator<Item = Pick<S>>,
    ) -> Self {
        self.groups.push(Group {
            label: Some(label.into()),
            picks: picks.into_iter().collect(),
        });
        self
    }

    /// `None`: as high as its place allows.
    pub fn max_height(mut self, points: Option<f32>) -> Self {
        self.max_height = points;
        self
    }

    pub fn font(mut self, font: TextStyle) -> Self {
        self.font = Some(font);
        self
    }

    pub fn autofocus(mut self, autofocus: bool) -> Self {
        self.autofocus = autofocus;
        self
    }

    /// Runs after every change of the text.
    pub fn on_query(mut self, run: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.query = Some(Rc::new(run));
        self
    }

    /// Runs on the first Escape. Without it Escape empties the field first.
    pub fn on_escape(mut self, run: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.escape = Some(Rc::new(run));
        self
    }

    /// Sees each key first, with the id of the lit row; `true` keeps it.
    pub fn on_key(
        mut self,
        run: impl Fn(&mut S, &KeyEvent, Option<&str>, &mut Tx) -> bool + 'static,
    ) -> Self {
        self.keys = Some(Rc::new(run));
        self
    }

    pub fn parts(
        self,
        look: Look,
        state: &CommandState,
        lens: impl Fn(&mut S) -> &mut CommandState + 'static,
    ) -> CommandParts {
        let lens: Lens<S, CommandState> = Rc::new(lens);
        let list_key = format!("{}-list", self.key);
        let rows: Rc<[(String, bool)]> = self
            .groups
            .iter()
            .flat_map(|group| group.picks.iter().map(Pick::entry))
            .collect();
        let lit = state.highlight.among(&rows).map(str::to_owned);
        let runs: Vec<(String, Option<Run<S>>)> = self
            .groups
            .iter()
            .flat_map(|group| &group.picks)
            .map(|pick| (pick.id.clone(), pick.run.clone()))
            .collect();

        let (edited, changed, keyed) = (Rc::clone(&lens), Rc::clone(&lens), Rc::clone(&lens));
        let (typed, cleared) = (self.query.clone(), self.query);
        let (escape, keys) = (self.escape, self.keys);
        let (scope, key_rows) = (list_key.clone(), Rc::clone(&rows));
        let mut input = Input::new(self.key, &state.query)
            .name(self.name.clone())
            .placeholder(self.placeholder)
            .on_edit(move |s: &mut S| &mut edited(s).query)
            .on_change(move |s: &mut S, tx: &mut Tx| {
                changed(s).highlight.reset();
                if let Some(query) = &typed {
                    query(s, tx);
                }
            })
            .on_key(move |s: &mut S, event: &KeyEvent, tx: &mut Tx| {
                let lit = keyed(s).highlight.among(&key_rows).map(str::to_owned);
                if let Some(keys) = &keys
                    && keys(s, event, lit.as_deref(), tx)
                {
                    return true;
                }
                if let Some(step) = step_for(event) {
                    if let Some(to) = moved(&key_rows, lit.as_deref(), step, false) {
                        tx.scroll_into_view_in(scope.clone(), row_key(&scope, &to));
                        keyed(s).highlight.set(to);
                    }
                    return true;
                }
                match event.key {
                    Key::Enter if event.mods == Mods::default() => {
                        let run = runs
                            .iter()
                            .find(|(id, _)| Some(id.as_str()) == lit.as_deref())
                            .and_then(|(_, run)| run.clone());
                        if let Some(run) = run {
                            run(s, tx);
                        }
                        true
                    }
                    Key::Escape => match &escape {
                        Some(escape) => {
                            escape(s, tx);
                            true
                        }
                        None if !keyed(s).query.text.is_empty() => {
                            keyed(s).clear();
                            keyed(s).query.focused = true;
                            if let Some(query) = &cleared {
                                query(s, tx);
                            }
                            true
                        }
                        None => false,
                    },
                    _ => false,
                }
            });
        if let Some(font) = self.font {
            input = input.font(font);
        }
        if self.autofocus {
            input = input.autofocus();
        }
        let mut input = input
            .bare(look)
            .role("combobox")
            .expanded(true)
            .controls(list_key.clone());
        if let Some(lit) = &lit {
            input = input.active_descendant(row_key(&list_key, lit));
        }

        let highlight: Lens<S, Highlight> = {
            let lens = Rc::clone(&lens);
            Rc::new(move |s| &mut lens(s).highlight)
        };
        let nothing: Run<S> = Rc::new(|_, _| {});
        let mut list = col()
            .key(list_key.clone())
            .role("listbox")
            .label(self.name)
            .items_stretch()
            .shrink()
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .scroll_margin(4.0)
            .preserve_focus_on_press(true);
        if let Some(most) = self.max_height {
            list = list.max_h(most);
        }
        if rows.is_empty() {
            if let Some(empty) = self.empty {
                list = list.child(
                    row().justify_center().py(24.0).child(
                        text(empty)
                            .font(font::XS_RELAXED)
                            .color(look.theme.popover_foreground),
                    ),
                );
            }
        } else {
            for (at, group) in self.groups.into_iter().enumerate() {
                if group.picks.is_empty() {
                    continue;
                }
                let mut rows = col()
                    .key(format!("group-{at}"))
                    .role("group")
                    .items_stretch()
                    .padding(4.0);
                if let Some(label) = group.label {
                    rows = rows.child(command_label(look, &label)).label(label);
                }
                rows = rows.children(group.picks.into_iter().map(|pick| {
                    let is_lit = lit.as_deref() == Some(pick.id.as_str());
                    pick.build(look, &list_key, is_lit, &highlight, &nothing)
                }));
                list = list.child(rows);
            }
        }
        CommandParts {
            input,
            list: still(list),
        }
    }

    /// The field in its box over the list, for a popover or a dialog.
    pub fn build(
        self,
        look: Look,
        state: &CommandState,
        lens: impl Fn(&mut S) -> &mut CommandState + 'static,
    ) -> El {
        let CommandParts { input, list } = self.parts(look, state, lens);
        col()
            .items_stretch()
            .w_full()
            .min_h(0.0)
            .shrink()
            .radius(radius::XL)
            .fill(look.theme.popover)
            .padding(4.0)
            .child(
                col()
                    .items_stretch()
                    .px(4.0)
                    .pt(4.0)
                    .child(command_field(look, input)),
            )
            .child(list)
    }
}

/// The box around the field, with the magnifier. The ring shows with the
/// focus, inside its edge.
pub fn command_field(look: Look, input: El) -> El {
    row()
        .h(32.0)
        .items_center()
        .gap(6.0)
        .px(9.0)
        .radius(radius::MD)
        .fill(field_fill(look))
        .focus_within_ring(2.0, -2.0, look.theme.ring)
        .child(
            icons::stroke(&SEARCH, 14.0, 1.65)
                .color(look.theme.muted_foreground)
                .a11y_hidden(),
        )
        .child(input)
}

fn command_label(look: Look, name: &str) -> El {
    row().px(8.0).py(6.0).a11y_hidden().child(
        text(name.to_owned())
            .font(font::medium(font::XS))
            .color(look.theme.muted_foreground),
    )
}
