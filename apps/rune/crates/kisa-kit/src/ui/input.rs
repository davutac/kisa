//! Text fields: one line, many lines, and secrets.
//!
//! The screen keeps a `rune::TextEdit` (or a `rune::SecretInput`) in its state
//! and hands it in by reference, with the accessor for changes. The field's
//! key is the editor's own, so `tx.focus(key, false)` puts the caret in it.

use crate::font;
use crate::look::Look;
use crate::paint::radius;
use crate::ui::button::ring_shadow;
use crate::ui::field_menu::field_menu;
use crate::ui::surface::{dimmed, field_fill, invalid_ring};
use rune::{El, KeyEvent, SecretInput, TextEdit, TextStyle, Tx, row, secret_input};
use rune_headless::text_field::TextField;

type Change = Box<dyn FnOnce(TextField) -> TextField>;

/// `text-sm md:text-xs/relaxed`.
pub fn field_font(look: Look) -> TextStyle {
    if look.md { font::XS_RELAXED } else { font::SM }
}

/// Puts other text into a field. A new `TextEdit` says it has no focus, which
/// would take the focus from the field, so what the old one said is kept.
pub fn put_text(edit: &mut TextEdit, text: impl Into<String>) {
    let focused = edit.focused;
    *edit = TextEdit::new(text);
    edit.focused = focused;
}

/// The box around a field's text: its fill, its focus ring, or the ring of a
/// wrong value. It takes presses for the editor inside it.
pub fn field_box(look: Look, invalid: bool) -> El {
    let el = field_surface(look, invalid);
    if invalid {
        el
    } else {
        el.focus_within_ring(2.0, 0.0, look.theme.ring)
    }
}

/// [`field_box`] for a field with buttons in it: the ring shows for the text
/// field keyed `input` alone.
pub fn field_box_for(look: Look, input: &str, invalid: bool) -> El {
    let el = field_surface(look, invalid);
    if invalid {
        el
    } else {
        el.focus_ring_for(input, 2.0, 0.0, look.theme.ring)
            .focus_ring_always()
    }
}

fn field_surface(look: Look, invalid: bool) -> El {
    let el = TextField::textbox_container(row())
        .radius(radius::MD)
        .fill(field_fill(look));
    if invalid {
        el.box_shadow(ring_shadow(2.0, invalid_ring(look)))
    } else {
        el
    }
}

/// A one-line field, or with [`Self::area`] one that wraps and grows.
pub struct Input<'a> {
    key: String,
    edit: &'a TextEdit,
    name: Option<String>,
    description: Option<String>,
    placeholder: String,
    area: Option<f32>,
    max_height: Option<f32>,
    font: Option<TextStyle>,
    disabled: bool,
    invalid: bool,
    autofocus: bool,
    spellcheck: bool,
    changes: Vec<Change>,
}

impl<'a> Input<'a> {
    pub fn new(key: impl Into<String>, edit: &'a TextEdit) -> Self {
        Self {
            key: key.into(),
            edit,
            name: None,
            description: None,
            placeholder: String::new(),
            area: None,
            max_height: None,
            font: None,
            disabled: false,
            invalid: false,
            autofocus: false,
            spellcheck: false,
            changes: Vec::new(),
        }
    }

    /// The accessible name. The placeholder stands in when there is none.
    pub(crate) fn key(&self) -> &str {
        &self.key
    }

    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// `components/ui/textarea.tsx`: wraps, at least 64 high, as high as its
    /// text. Return starts a new line.
    pub fn area(mut self) -> Self {
        self.area = Some(64.0);
        self
    }

    /// An [`Self::area`] with another least height.
    pub fn min_height(mut self, points: f32) -> Self {
        self.area = Some(points);
        self
    }

    /// Where an area stops growing and scrolls.
    pub fn max_height(mut self, points: f32) -> Self {
        self.max_height = Some(points);
        self
    }

    /// A style of its own, such as `font-mono`.
    pub fn font(mut self, font: TextStyle) -> Self {
        self.font = Some(font);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }

    /// Takes the focus when the dialog it is in opens.
    pub fn autofocus(mut self) -> Self {
        self.autofocus = true;
        self
    }

    /// Underlines misspelled words, and offers others for them in the field's menu. For prose: not
    /// for names, addresses or searches.
    pub fn spellcheck(mut self) -> Self {
        self.spellcheck = true;
        self
    }

    fn change(mut self, change: impl FnOnce(TextField) -> TextField + 'static) -> Self {
        self.changes.push(Box::new(change));
        self
    }

    /// Where the text is kept. Without it the field cannot be typed in.
    pub fn on_edit<S: 'static>(
        self,
        f: impl for<'s> Fn(&'s mut S) -> &'s mut TextEdit + 'static,
    ) -> Self {
        self.change(move |field| field.on_edit(f))
    }

    pub fn on_change<S: 'static>(self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.change(move |field| field.on_change(f))
    }

    pub fn on_submit<S: 'static>(self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.change(move |field| field.on_submit(f))
    }

    pub fn on_blur<S: 'static>(self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.change(move |field| field.on_blur(f))
    }

    /// Sees keys before the editor does; `true` keeps them from it.
    pub fn on_key<S: 'static>(
        self,
        f: impl Fn(&mut S, &KeyEvent, &mut Tx) -> bool + 'static,
    ) -> Self {
        self.change(move |field| field.on_key(f))
    }

    /// Any other setting of the headless field.
    pub fn with(self, change: impl FnOnce(TextField) -> TextField + 'static) -> Self {
        self.change(change)
    }

    /// The editor alone, without a box: for [`InputGroup`](super::input_group)
    /// and the like.
    pub fn bare(self, look: Look) -> El {
        let style = self.font.unwrap_or(field_font(look));
        let mut field = if self.area.is_some() {
            TextField::area(self.edit, style).return_inserts_newline(true)
        } else {
            TextField::input(self.edit, style)
        };
        field = field
            .key(self.key)
            .label_opt(self.name)
            .description_opt(self.description)
            .invalid(self.invalid)
            .disabled(self.disabled)
            .indent_with_tab(false)
            .placeholder(self.placeholder, look.theme.muted_foreground);
        for change in self.changes {
            field = change(field);
        }
        let el = field_menu(field.build(), Some(self.edit))
            .selection_color(look.selection)
            .no_focus_ring()
            .spellcheck(self.spellcheck)
            .grow(1.0)
            .min_w(0.0);
        if self.autofocus { el.autofocus() } else { el }
    }

    pub fn build(self, look: Look) -> El {
        let (area, max, invalid, disabled) =
            (self.area, self.max_height, self.invalid, self.disabled);
        let editor = self.bare(look);
        let shell = field_box(look, invalid).w_full().min_w(0.0).px(9.0);
        let shell = match area {
            None => shell.h(28.0).items_center().child(editor),
            Some(least) => {
                let editor = match max {
                    Some(max) => editor.max_h(max - 18.0),
                    None => editor,
                };
                shell
                    .min_h(least)
                    .py(9.0)
                    .items_start()
                    .child(editor.w_full())
            }
        };
        dimmed(look, shell, disabled)
    }
}

/// A field for a secret. Its text never reaches the accessibility tree, the
/// undo stack, the clipboard or `Debug` output; see `rune::SecretInput`.
pub struct SecretField<'a> {
    key: String,
    secret: &'a SecretInput,
    name: String,
    placeholder: String,
    disabled: bool,
    invalid: bool,
    autofocus: bool,
    changes: Vec<Box<dyn FnOnce(El) -> El>>,
}

impl<'a> SecretField<'a> {
    pub fn new(key: impl Into<String>, name: impl Into<String>, secret: &'a SecretInput) -> Self {
        Self {
            key: key.into(),
            secret,
            name: name.into(),
            placeholder: String::new(),
            disabled: false,
            invalid: false,
            autofocus: false,
            changes: Vec::new(),
        }
    }

    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }

    pub fn autofocus(mut self) -> Self {
        self.autofocus = true;
        self
    }

    pub fn on_edit<S: 'static>(
        mut self,
        f: impl for<'s> Fn(&'s mut S) -> &'s mut SecretInput + 'static,
    ) -> Self {
        self.changes.push(Box::new(move |el| el.on_secret_edit(f)));
        self
    }

    pub fn on_change<S: 'static>(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.changes.push(Box::new(move |el| el.on_input_change(f)));
        self
    }

    pub fn on_submit<S: 'static>(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.changes.push(Box::new(move |el| el.on_submit(f)));
        self
    }

    pub fn build(self, look: Look) -> El {
        let theme = look.theme;
        let mut editor = secret_input(self.secret, field_font(look))
            .key(self.key)
            .label(self.name)
            .invalid(self.invalid)
            .no_focus_ring()
            .grow(1.0)
            .min_w(0.0)
            .placeholder(self.placeholder, theme.muted_foreground);
        if self.disabled {
            editor = editor.focusable(false).disabled(true);
        } else {
            editor = field_menu(editor, None);
            for change in self.changes {
                editor = change(editor);
            }
            if self.autofocus {
                editor = editor.autofocus();
            }
        }
        let shell = field_box(look, self.invalid)
            .w_full()
            .min_w(0.0)
            .h(28.0)
            .px(9.0)
            .items_center()
            .child(editor);
        dimmed(look, shell, self.disabled)
    }
}
