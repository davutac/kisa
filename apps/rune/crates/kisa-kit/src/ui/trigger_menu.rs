//! Suggestions at the caret of an editor, for what is typed after a trigger
//! such as `/`.
//!
//! The editor keeps the focus and the text. It asks [`TriggerMenu::on_key`]
//! about each key first, and gives the caret's place.

use crate::font;
use crate::island::still;
use crate::look::Look;
use crate::popup::popup_frame;
use crate::ui::picks::{Highlight, Pick, moved, row_key, step_for};
use crate::ui::popup_list::list_panel;
use crate::ui::{Lens, Run};
use rune::{Align, El, Key, KeyEvent, Mods, Side, Tx, col, row, text};
use rune_headless::{FloatingPlacement, Placement};
use std::rc::Rc;

/// `max-h-40`.
const HIGHEST: f32 = 160.0;
/// `min-w-56`.
const NARROWEST: f32 = 224.0;

pub struct TriggerMenu<S> {
    key: String,
    name: String,
    picks: Vec<Pick<S>>,
    empty: String,
}

impl<S: 'static> TriggerMenu<S> {
    pub fn new(key: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            name: name.into(),
            picks: Vec::new(),
            empty: String::new(),
        }
    }

    pub fn picks(mut self, picks: impl IntoIterator<Item = Pick<S>>) -> Self {
        self.picks.extend(picks);
        self
    }

    /// Stands in for the rows while nothing matches.
    pub fn empty(mut self, empty: impl Into<String>) -> Self {
        self.empty = empty.into();
        self
    }

    /// What the open menu does with a key of the editor: arrows move, Enter
    /// and Tab choose, Escape closes. `false` leaves it to the editor.
    pub fn on_key(
        &self,
        lens: impl Fn(&mut S) -> &mut Highlight + 'static,
        close: impl Fn(&mut S, &mut Tx) + 'static,
    ) -> impl Fn(&mut S, &KeyEvent, &mut Tx) -> bool + 'static {
        let rows: Vec<_> = self.picks.iter().map(Pick::entry).collect();
        let runs: Vec<_> = self.picks.iter().map(|pick| pick.run.clone()).collect();
        let scope = self.key.clone();
        move |s, event, tx| {
            let lit = lens(s).among(&rows).map(str::to_owned);
            if let Some(step) = step_for(event) {
                if event.mods.cmd {
                    return false;
                }
                if let Some(to) = moved(&rows, lit.as_deref(), step, true) {
                    tx.scroll_into_view_in(scope.clone(), row_key(&scope, &to));
                    lens(s).set(to);
                }
                return true;
            }
            if event.mods != Mods::default() {
                return false;
            }
            match event.key {
                Key::Enter | Key::Tab => {
                    let run = rows
                        .iter()
                        .position(|(id, _)| Some(id.as_str()) == lit.as_deref())
                        .and_then(|at| runs[at].clone());
                    let chosen = run.is_some();
                    if let Some(run) = run {
                        run(s, tx);
                    }
                    chosen
                }
                Key::Escape => {
                    close(s, tx);
                    true
                }
                _ => false,
            }
        }
    }

    /// Puts the open menu into `layer`, under `caret`: `[x, y, w, h]` in the
    /// window, as `Cx::caret` reads it.
    pub fn build(
        self,
        look: Look,
        highlight: &Highlight,
        lens: impl Fn(&mut S) -> &mut Highlight + 'static,
        caret: [f32; 4],
        layer: &mut Vec<El>,
    ) {
        let lens: Lens<S, Highlight> = Rc::new(lens);
        let rows: Vec<_> = self.picks.iter().map(Pick::entry).collect();
        let lit = highlight.among(&rows).map(str::to_owned);
        let nothing: Run<S> = Rc::new(|_, _| {});
        let mut list = col().items_stretch();
        if rows.is_empty() {
            list = list.child(
                row().px(8.0).py(6.0).child(
                    text(self.empty)
                        .font(font::XS)
                        .color(look.theme.muted_foreground),
                ),
            );
        }
        list = list.children(self.picks.into_iter().map(|pick| {
            let is_lit = lit.as_deref() == Some(pick.id.as_str());
            pick.build(look, &self.key, is_lit, &lens, &nothing)
        }));
        let panel = list_panel(look, list).min_w(NARROWEST).max_h(HIGHEST);
        let surface = popup_frame(look, Side::Bottom, Align::Start)
            .key(self.key)
            .role("listbox")
            .label(self.name)
            .preserve_focus_on_press(true)
            .child(still(panel));
        layer.push(
            FloatingPlacement::new(Placement::BottomStart)
                .gap(4.0)
                .apply_rect(surface, caret),
        );
    }
}
