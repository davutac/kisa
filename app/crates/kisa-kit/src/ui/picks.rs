//! Rows that are chosen from a text field beside them, which keeps the focus:
//! the command list, address suggestions, the slash commands.

use crate::look::Look;
use crate::ui::popup_list::{picked_row, row_text};
use crate::ui::{Lens, Run};
use rune::{El, Icon, Key, KeyEvent, Tx, icon};
use std::rc::Rc;

/// Which row is lit. It follows the pointer as well as the keys.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Highlight(Option<String>);

impl Highlight {
    /// Back to the first row, as after every change of what was typed.
    pub fn reset(&mut self) {
        self.0 = None;
    }

    pub fn set(&mut self, id: impl Into<String>) {
        self.0 = Some(id.into());
    }

    /// The lit row among those that are there now: the first one that can be
    /// chosen, if the one it was has gone.
    pub(crate) fn among<'a>(&'a self, rows: &'a [(String, bool)]) -> Option<&'a str> {
        let enabled = |(id, disabled): &'a (String, bool)| (!disabled).then_some(id.as_str());
        let kept = self.0.as_deref();
        rows.iter()
            .filter_map(enabled)
            .find(|id| Some(*id) == kept)
            .or_else(|| rows.iter().find_map(enabled))
    }
}

/// Where a key moves the highlight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    By(isize),
    First,
    Last,
}

/// Arrows, pages, and Control-N and Control-P as everywhere on macOS.
pub(crate) fn step_for(event: &KeyEvent) -> Option<Step> {
    let mods = event.mods;
    match &event.key {
        Key::Down if mods.cmd => Some(Step::Last),
        Key::Up if mods.cmd => Some(Step::First),
        Key::Down => Some(Step::By(1)),
        Key::Up => Some(Step::By(-1)),
        Key::PageDown => Some(Step::By(10)),
        Key::PageUp => Some(Step::By(-10)),
        Key::Text(text) if mods.ctrl && !mods.cmd && !mods.alt && !mods.shift => {
            match text.as_str() {
                "n" => Some(Step::By(1)),
                "p" => Some(Step::By(-1)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The row `step` away from the lit one. `wraps`: a single step over an end
/// goes on at the other.
pub(crate) fn moved(
    rows: &[(String, bool)],
    from: Option<&str>,
    step: Step,
    wraps: bool,
) -> Option<String> {
    let enabled: Vec<&str> = rows
        .iter()
        .filter(|(_, disabled)| !disabled)
        .map(|(id, _)| id.as_str())
        .collect();
    let last = enabled.len().checked_sub(1)?;
    let at = enabled.iter().position(|id| Some(*id) == from);
    let to = match (step, at) {
        (Step::First, _) => 0,
        (Step::Last, _) => last,
        (Step::By(by), None) => {
            if by > 0 {
                0
            } else {
                last
            }
        }
        (Step::By(1), Some(at)) if wraps && at == last => 0,
        (Step::By(-1), Some(0)) if wraps => last,
        (Step::By(by), Some(at)) => at.saturating_add_signed(by).min(last),
    };
    Some(enabled[to].to_owned())
}

type Draw = Rc<dyn Fn(Look, bool) -> Vec<El>>;

/// One row to choose.
pub struct Pick<S> {
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) disabled: bool,
    pub(crate) run: Option<Run<S>>,
    draw: Draw,
    shape: Option<Rc<dyn Fn(El) -> El>>,
}

impl<S: 'static> Pick<S> {
    /// `id` tells it from the other rows of its list.
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        let label = label.into();
        let shown = label.clone();
        Self {
            id: id.into(),
            label,
            disabled: false,
            run: None,
            draw: Rc::new(move |look, _| vec![row_text(look, shown.clone())]),
            shape: None,
        }
    }

    /// An icon before what is there already: muted, and as the text on the
    /// lit row.
    pub fn icon(mut self, art: &'static Icon, size: f32) -> Self {
        let rest = self.draw;
        self.draw = Rc::new(move |look, lit| {
            let color = if lit {
                look.theme.accent_foreground
            } else {
                look.theme.muted_foreground
            };
            let mut children = vec![icon(art, size).color(color).a11y_hidden()];
            children.extend(rest(look, lit));
            children
        });
        self
    }

    /// Draws the row's content in place of its label, which goes on naming
    /// it. The flag says whether the row is lit.
    pub fn content(mut self, draw: impl Fn(Look, bool) -> Vec<El> + 'static) -> Self {
        self.draw = Rc::new(draw);
        self
    }

    /// Changes the row's box: its height, its padding, its gap.
    pub fn shape(mut self, shape: impl Fn(El) -> El + 'static) -> Self {
        self.shape = Some(Rc::new(shape));
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_choose(mut self, run: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.run = Some(Rc::new(run));
        self
    }

    pub(crate) fn entry(&self) -> (String, bool) {
        (self.id.clone(), self.disabled)
    }

    /// The row itself. `list` is the key of the list it is in.
    pub(crate) fn build(
        self,
        look: Look,
        list: &str,
        lit: bool,
        highlight: &Lens<S, Highlight>,
        choose: &Run<S>,
    ) -> El {
        let mut row = picked_row(look, lit).children((self.draw)(look, lit));
        if let Some(shape) = self.shape {
            row = shape(row);
        }
        row = row
            .key(row_key(list, &self.id))
            .role("option")
            .label(self.label)
            .checked(lit)
            .disabled(self.disabled)
            .focusable(false);
        if self.disabled {
            return row.opacity(0.5);
        }
        let over = Rc::clone(highlight);
        let id = self.id;
        row = row.on_pointer_move_local(move |s: &mut S, _, tx: &mut Tx| {
            let highlight = over(s);
            if highlight.0.as_deref() == Some(id.as_str()) {
                tx.live_only();
            } else {
                highlight.set(id.clone());
            }
        });
        let choose = Rc::clone(choose);
        let run = self.run;
        row.on_press(move |s: &mut S, tx: &mut Tx| {
            if let Some(run) = &run {
                run(s, tx);
            }
            choose(s, tx);
        })
    }
}

pub(crate) fn row_key(list: &str, id: &str) -> String {
    format!("{list}-{id}")
}
