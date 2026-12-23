//! What the parts of the editor share: sections, labelled fields, and choices of a few drawn as a
//! track with the chosen one raised on it.

use super::super::super::rows::{FieldLook, field};
use super::draft::{Draft, Mode};
use super::{edit, editor};
use crate::ui::Ui;
use kisa_kit::island::still;
use kisa_kit::paint::{radius, shadow, shadows};
use kisa_kit::theme::pct;
use kisa_kit::ui::input::Input;
use kisa_kit::ui::toggle::toggle_group;
use kisa_kit::{Look, font};
use rune::{El, Orientation, TextEdit, Tx, col, row, text};
use rune_headless::{TabItem, Tabs, Toggle};

pub(super) fn section(look: Look, title: &str, action: Option<El>, children: Vec<El>) -> El {
    col()
        .items_stretch()
        .gap(10.0)
        .role("region")
        .label(title.to_owned())
        .child(
            row()
                .min_h(24.0)
                .items_center()
                .justify_between()
                .gap(12.0)
                .child(section_title(look, title).role("heading").level(3))
                .children(action),
        )
        .children(children)
}

pub(super) fn section_title(look: Look, title: &str) -> El {
    text(title.to_owned())
        .font(font::medium(font::XS))
        .color(look.theme.popover_foreground)
}

/// The quiet label of one field.
pub(super) fn caption(look: Look, label: &str) -> El {
    text(label.to_owned())
        .font(font::XS)
        .color(look.theme.muted_foreground)
}

pub(super) struct TextRow<'a> {
    pub key: &'a str,
    pub label: &'a str,
    pub placeholder: &'a str,
    pub max: usize,
    pub invalid: bool,
    pub disabled: bool,
}

type Lens = fn(&mut Draft) -> Option<&mut TextEdit>;

/// A label over a text field that writes into the draft.
pub(super) fn labelled(look: Look, about: TextRow, text: &TextEdit, lens: Lens) -> El {
    let input = Input::new(about.key, text)
        .name(about.label)
        .placeholder(about.placeholder)
        .spellcheck();
    col()
        .items_stretch()
        .gap(6.0)
        .min_w(0.0)
        .child(caption(look, about.label))
        .child(field(
            look,
            wired(input, lens),
            FieldLook {
                max: about.max,
                invalid: about.invalid,
                disabled: about.disabled,
                area: None,
            },
        ))
}

/// Connects a field to its place in the draft, which may be gone by the time a key arrives.
pub(super) fn wired(
    input: Input,
    lens: impl Fn(&mut Draft) -> Option<&mut TextEdit> + 'static,
) -> Input {
    input
        .with(|field| field.on_edit_opt(move |ui: &mut Ui| lens(&mut editor(ui).draft)))
        .on_change(|ui: &mut Ui, _: &mut Tx| edit(ui, |_| {}))
}

fn track() -> El {
    row().gap(2.0).padding(2.0).radius(radius::LG).self_start()
}

fn segment(look: Look, content: El, side: f32, is_on: bool) -> El {
    let theme = look.theme;
    let face = row()
        .h(24.0)
        .center()
        .px(side)
        .radius(radius::MD)
        .focus_ring(2.0, 0.0, theme.ring);
    let content = if is_on {
        content.color(theme.foreground)
    } else {
        content
            .color(theme.muted_foreground)
            .group_color(theme.foreground)
    };
    let face = still(face.child(content.a11y_hidden()));
    if is_on {
        shadows(
            face.fill(theme.pick(theme.background, pct(theme.foreground, 0.15))),
            shadow::XS,
        )
    } else {
        face.hover_group_pointer()
    }
}

/// One of a few choices.
pub(super) struct Choice<T> {
    pub value: T,
    pub name: &'static str,
    /// What shows, unless it is the name.
    pub face: Option<El>,
    pub help: Option<&'static str>,
}

impl<T> Choice<T> {
    pub fn new(value: T, name: &'static str) -> Self {
        Self {
            value,
            name,
            face: None,
            help: None,
        }
    }

    pub fn face(mut self, face: El) -> Self {
        self.face = Some(face);
        self
    }

    pub fn help(mut self) -> Self {
        self.help = Some(self.name);
        self
    }
}

pub(super) fn words(label: &str) -> El {
    text(label.to_owned()).font(font::medium(font::XS))
}

pub(super) fn segments<T: Copy + PartialEq + 'static>(
    look: Look,
    name: &str,
    current: T,
    disabled: bool,
    choices: Vec<Choice<T>>,
    choose: impl Fn(&mut Ui, T) + Clone + 'static,
) -> El {
    let choices = choices.into_iter().map(|choice| {
        let is_on = choice.value == current;
        let face = choice.face.unwrap_or_else(|| words(choice.name));
        let (value, choose) = (choice.value, choose.clone());
        let segment = Toggle::new(
            is_on,
            segment(look, face, 10.0, is_on).key(format!("{name}-{}", choice.name)),
        )
        .label(choice.name)
        .disabled(disabled)
        .on_toggle_tx(move |ui: &mut Ui, _: &mut Tx| choose(ui, value))
        .build();
        match choice.help {
            Some(help) => segment.help(help),
            None => segment,
        }
    });
    let group = toggle_group(name)
        .gap(2.0)
        .padding(2.0)
        .radius(radius::LG)
        .self_start()
        .fill(look.theme.muted)
        .children(choices);
    if disabled { group.opacity(0.5) } else { group }
}

/// Card or Freeform, with the form it shows as its panel.
pub(super) fn mode_tabs(look: Look, mode: Mode, form: El) -> (El, El) {
    let mut form = Some(form);
    let mut tabs = Tabs::new("signature-mode")
        .label("Signature editor mode")
        .orientation(Orientation::Horizontal)
        .selected(usize::from(mode == Mode::Freeform))
        .tablist(track().fill(look.theme.muted))
        .on_select_tx(|ui: &mut Ui, _, id: &str, _: &mut Tx| {
            let mode = if id == "freeform" {
                Mode::Freeform
            } else {
                Mode::Card
            };
            edit(ui, |draft| draft.mode = mode);
        });
    for (id, label, of) in [
        ("card", "Card", Mode::Card),
        ("freeform", "Freeform", Mode::Freeform),
    ] {
        let is_on = of == mode;
        let mut tab = TabItem::new(id, label).trigger(segment(look, words(label), 10.0, is_on));
        if is_on && let Some(form) = form.take() {
            tab = tab.panel(form);
        }
        tabs = tabs.tab(tab);
    }
    let (strip, panel) = tabs.build_parts();
    (strip, panel.unwrap_or_else(col).items_stretch())
}
